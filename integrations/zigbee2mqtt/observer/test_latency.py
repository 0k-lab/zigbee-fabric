import json
import unittest
from latency import summarize


class Latency(unittest.TestCase):
    def test_metrics(self):
        lines = [f"z2m: Pilot private name ep=1 OFF command_ms={i} queue_ms=0 report_ms=30 state=OFF"
                 for i in range(1,21)]
        out = summarize(lines)
        self.assertEqual(out["command_ms"], dict(n=20,p50=10,p95=19))
        self.assertNotIn("private", json.dumps(out))
        self.assertEqual(out["queue_ms"]["n"],20)
        self.assertEqual(out["report_ms"]["n"],20)

    def test_not_packet_loss(self):
        out = summarize([
            "z2m: Pilot lamp ep=1 ON command_ms=1 superseded=true",
            "z2m: Pilot lamp ep=1 ON command_ms=2 readback_ms=42 state=OFF",
            "z2m: Pilot opaque ep=2 TOGGLE command_ms=3 readback_ms=45 state=ON",
            "z2m: Failed to configure 'lamp'",
            "z2m: Publish 'set' 'state' to 'lamp' failed: timeout",
        ])
        self.assertEqual(out["command_ms"]["n"],3)
        self.assertEqual(out["report_ms"]["n"],0)
        self.assertEqual(out["readback_ms"],dict(n=1,p50=45,p95=45))
        for k in ("configuration_errors","superseded","publish_errors","mismatch"):
            self.assertEqual(out[k],1)


if __name__ == "__main__":
    unittest.main()
