"""Stands in for the background app so the window can be seen in any state.

Usage: fake_daemon.py '<snapshot tuple>'   (run on a private D-Bus)
Prints every change the window asks for.
"""
import sys
from gi.repository import Gio, GLib

SIGNATURE = "(byibiubybttyy)"
XML = """<node><interface name="io.github.shohagranasuvo.shutproof.Control1">
<method name="SetEnabled"><arg type="b" direction="in"/></method>
<method name="SetSkipPassword"><arg type="b" direction="in"/></method>
<method name="SetBatteryLimit"><arg type="y" direction="in"/></method>
<method name="Snapshot">%s</method></interface></node>""" % "".join(
    f'<arg type="{c}" direction="out"/>' for c in SIGNATURE.strip("()"))
state = list(eval(sys.argv[1]))

def on_call(_bus, _sender, _path, _iface, method, args, reply):
    if method == "Snapshot":
        return reply.return_value(GLib.Variant(SIGNATURE, tuple(state)))
    value = args.unpack()[0]
    print(method, value, flush=True)
    if method == "SetEnabled":
        state[0], state[1] = value, int(value)
    elif method == "SetSkipPassword":
        state[8] = value
    else:
        state[7] = value
    reply.return_value(None)

def on_bus(bus, _name):
    node = Gio.DBusNodeInfo.new_for_xml(XML)
    bus.register_object("/io/github/shohagranasuvo/shutproof", node.interfaces[0], on_call, None, None)

Gio.bus_own_name(Gio.BusType.SESSION, "io.github.shohagranasuvo.shutproof", 0, on_bus, None, None)
GLib.MainLoop().run()
