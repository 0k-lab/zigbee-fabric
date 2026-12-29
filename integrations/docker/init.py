"""Create a fresh standalone lab using the Debian package's provisioner."""
import os
from pathlib import Path
from types import SimpleNamespace
import runpy
import json

os.umask(0o077)
release=Path(__file__).resolve().parent
app=SimpleNamespace(**runpy.run_path(str(release/"install.py")))
args=app.parse(docker=True)
root=Path("/state")
app.require(args.action=="init" and app.host_name(release)=="fabric-coordinator", "Expected standalone init")
app.require(os.geteuid()!=0 and root.stat().st_uid==os.geteuid() and not root.stat().st_mode & 0o077,
            "Use a private directory owned by the non-root operator")
app.require(not any(root.iterdir()), "Refusing to initialize a nonempty directory")
app.require(args.router_eui!=args.eui and args.coordinator_ip!=args.router_ip, "Use distinct AP and coordinator identities")
if args.panel_user is not None:
    app.require(args.panel_user and args.panel_user != args.mqtt_user, "Use a separate read-only panel account")
mqtt=app.mqtt_settings(args)
if args.panel_user is not None:
    viewer=SimpleNamespace(**vars(args))
    viewer.mqtt_user=args.panel_user
    panel=app.mqtt_settings(viewer, "Panel MQTT password: ")
pan=root/"pan"
app.provision(release,pan,args)
client=app.client_config(pan,args.eui,mqtt,args.ha,True)
for directory,name,data in [
    ("z2m","configuration.yaml",client),
    ("observer","observer.json",app.observer_config(client,args.eui)),
]:
    (root/directory).mkdir()
    with (root/directory/name).open("x") as f:
        json.dump(data,f)
if args.panel_user is not None:
    with (root/"panel.json").open("x") as f:
        json.dump(panel,f)
print("Fresh PAN initialized. Keep the entire state directory private and persistent.")
