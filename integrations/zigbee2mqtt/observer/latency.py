#!/usr/bin/env python3
"""Aggregate control timings and client errors from journalctl -o cat. Never export device names."""
from collections import Counter
from math import ceil
import json
import re
import sys

COMMAND = re.compile(r"\bz2m: Pilot .+? ep=\d+ (ON|OFF|TOGGLE) command_ms=(\d+)( .*)?$")
TIME_REPLY_ERROR = re.compile(r"\bRead response to \S+ failed \(ZCL command \S+ genTime\.readRsp\(")
FIELD = re.compile(r"\b(queue_ms|report_ms|readback_ms|state|superseded)=([^ ]+)")
APS_TIMEOUT = "Ziggurat command 18 status 7 (APS ACK timeout)"
CLIENT_TIMEOUT = "Ziggurat request timed out"


def summarize(lines):
    series = {name: [] for name in ("command_ms", "queue_ms", "report_ms", "readback_ms")}
    counts = Counter()
    for line in lines:
        match = COMMAND.search(line.rstrip())
        if not match:
            if "Failed to configure " in line:
                counts["configuration_errors"] += 1
            elif "Publish 'set'" in line and "failed" in line:
                counts["publish_errors"] += 1
            elif "Publish 'get'" in line and " failed: " in line:
                error = line.rpartition(" failed: ")[2]
                counts["get_errors"] += 1
                if APS_TIMEOUT in error:
                    counts["get_aps_timeouts"] += 1
                elif CLIENT_TIMEOUT in error:
                    counts["get_client_timeouts"] += 1
                elif "Ziggurat reply timeout" in error:
                    counts["get_reply_timeouts"] += 1
                if " zcl=matched" in error:
                    counts["get_errors_with_reply"] += 1
            elif TIME_REPLY_ERROR.search(line):
                if APS_TIMEOUT in line:
                    counts["time_reply_aps_timeouts"] += 1
                elif CLIENT_TIMEOUT in line:
                    counts["time_reply_client_timeouts"] += 1
                else:
                    counts["time_reply_other_errors"] += 1
            continue
        requested, duration, tail = match.groups()
        if len(duration) > 9:
            continue
        fields = dict(FIELD.findall(tail or ""))
        series["command_ms"].append(int(duration))
        queue = fields.get("queue_ms", "")
        if re.fullmatch("[0-9]{1,9}", queue):
            series["queue_ms"].append(int(queue))
        if fields.get("superseded") == "true":
            counts["superseded"] += 1
            continue
        state = fields.get("state")
        if state not in ("OFF", "ON"):
            counts["unconfirmed"] += 1
            continue
        if requested not in (state, "TOGGLE"):
            counts["mismatch"] += 1
            continue
        for key in ("report_ms", "readback_ms"):
            if re.fullmatch("[0-9]{1,9}", fields.get(key, "")):
                series[key].append(int(fields[key]))
                break

    out = dict(counts)
    for name, values in series.items():
        values.sort()
        n = len(values)
        out[name] = {"n": n, **({f"p{p}": values[ceil(n*p/100)-1] for p in (50,95)} if n else {})}
    return out


if __name__ == "__main__":
    print(json.dumps(summarize(sys.stdin)))
