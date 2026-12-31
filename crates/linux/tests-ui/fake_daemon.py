"""Stands in for the background app so the window can be seen in any state.

Usage: fake_daemon.py <file>   (run on a private D-Bus)
The file holds a snapshot as `key=value` lines. Prints every change the window asks for.
"""
import sys
import time
from gi.repository import Gio, GLib

SETTERS = {"SetEnabled": ("b", "enabled"), "SetSkipPassword": ("b", "skip_password"), "SetCool": ("b", "cool"),
           "SetBatteryLimit": ("y", "battery_limit"), "SetHeatLimit": ("y", "heat_limit"), "SetTimer": ("u", "timer")}
XML = '<node><interface name="io.github.shohagranasuvo.shutproof.Control1">%s<method name="Snapshot"><arg type="s" direction="out"/></method></interface></node>' % "".join(
    f'<method name="{m}"><arg type="{t}" direction="in"/></method>' for m, (t, _) in SETTERS.items())
state = dict(line.split("=", 1) for line in open(sys.argv[1]).read().splitlines() if not line.startswith("ai="))
tools = [line for line in open(sys.argv[1]).read().splitlines() if line.startswith("ai=")]

def on_call(_bus, _sender, _path, _iface, method, args, reply):
    if method == "Snapshot":
        text = "\n".join([f"{k}={v}" for k, v in state.items()] + tools)
        return reply.return_value(GLib.Variant("(s)", (text,)))
    value = args.unpack()[0]
    print(method, value, flush=True)
    key = SETTERS[method][1]
    if method == "SetTimer":
        state.update(enabled="true", state="1")
        state.pop("timer", None)
        if value:
            state["timer"] = f"{value}\t{int(time.time()) + value * 60}"
    else:
        state[key] = str(value).lower()
    if method == "SetEnabled":
        state["state"] = str(int(value))
        state.pop("timer", None)
    reply.return_value(None)

def on_bus(bus, _name):
    node = Gio.DBusNodeInfo.new_for_xml(XML)
    bus.register_object("/io/github/shohagranasuvo/shutproof", node.interfaces[0], on_call, None, None)

Gio.bus_own_name(Gio.BusType.SESSION, "io.github.shohagranasuvo.shutproof", 0, on_bus, None, None)
GLib.MainLoop().run()
