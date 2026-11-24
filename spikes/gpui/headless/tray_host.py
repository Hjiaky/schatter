#!/usr/bin/env python3
"""A stand-in for the part of a desktop that shows tray icons.

It takes the place of KDE's panel on the session bus: it accepts the
registration of a StatusNotifierItem, reads what the panel would draw
(title and icon), and after a while clicks the icon. What it saw goes to
the file named as its argument."""
import sys

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

out = open(sys.argv[1], "w", buffering=1)
click_after = float(sys.argv[2])
DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
ITEM = "org.kde.StatusNotifierItem"


def look(service, when):
    item = bus.get_object(service, "/StatusNotifierItem")
    props = dbus.Interface(item, "org.freedesktop.DBus.Properties")
    title = props.Get(ITEM, "Title")
    width, height, data = props.Get(ITEM, "IconPixmap")[0]
    at = (int(height) // 2 * int(width) + int(width) // 2) * 4
    a, r, g, b = (int(x) for x in data[at:at + 4])
    out.write(f"{when}: title {title!r}, icon {width}x{height}, centre #{r:02x}{g:02x}{b:02x}\n")
    return item


class Watcher(dbus.service.Object):
    def __init__(self):
        name = dbus.service.BusName("org.kde.StatusNotifierWatcher", bus)
        super().__init__(name, "/StatusNotifierWatcher")

    @dbus.service.method("org.kde.StatusNotifierWatcher", in_signature="s", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, service, sender=None):
        service = sender if service.startswith("/") else service
        out.write(f"registered: {service}\n")
        look(service, "at registration")

        def click():
            item = look(service, "before the click")
            dbus.Interface(item, ITEM).Activate(0, 0)
            GLib.timeout_add(1500, lambda: look(service, "after the click") and False)
            return False

        GLib.timeout_add(int(click_after * 1000), click)

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, interface, prop):
        return {
            "IsStatusNotifierHostRegistered": dbus.Boolean(True),
            "ProtocolVersion": dbus.Int32(0),
            "RegisteredStatusNotifierItems": dbus.Array([], signature="s"),
        }[prop]


Watcher()
GLib.MainLoop().run()
