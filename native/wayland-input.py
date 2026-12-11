#!/usr/bin/env python3
"""Keys and the pointer for the window under a headless Sway, which has no
xdotool: what `MEASURE_DISPLAY=wayland ./measure.sh` drives the program with.

It is a Wayland client of its own, written out on the wire so that nothing
has to be installed: a virtual keyboard (zwp_virtual_keyboard_v1) and a
virtual pointer (zwlr_virtual_pointer_v1), both of which Sway offers to any
client. It is started before the program, so that the seat has a keyboard and
a pointer when the program asks, and reads lines from a FIFO:

    key ctrl+shift+w     a key with its modifiers (ctrl, shift, alt)
    move X Y             the pointer to X, Y of the output
    click N              N clicks of the left button, 80 ms apart
    scroll N             N notches of the wheel up, 4 ms apart
    quit

    wayland-input.py FIFO WIDTH HEIGHT        (WAYLAND_DISPLAY says where)

It touches the seat, no file and no window. Under X11 the same is xdotool.
"""
import array
import os
import socket
import struct
import sys
import time

KEYMAP = """xkb_keymap {
  xkb_keycodes { include "evdev+aliases(qwerty)" };
  xkb_types { include "complete" };
  xkb_compat { include "complete" };
  xkb_symbols { include "pc+us+inet(evdev)" };
};
"""

# Linux input codes of what the measurement presses.
CODES = {
    "Escape": 1,
    "Tab": 15,
    "w": 17,
    "s": 31,
    "j": 36,
    "ctrl": 29,
    "shift": 42,
    "alt": 56,
}
MASKS = {"shift": 1, "ctrl": 4, "alt": 8}
BTN_LEFT = 0x110


class Wire:
    def __init__(self):
        path = os.environ["WAYLAND_DISPLAY"]
        if not path.startswith("/"):
            path = os.path.join(os.environ["XDG_RUNTIME_DIR"], path)
        self.s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.s.connect(path)
        self.next = 2
        self.buf = b""

    def new(self):
        self.next += 1
        return self.next - 1

    def send(self, obj, opcode, args=b"", fd=None):
        msg = struct.pack("<II", obj, ((8 + len(args)) << 16) | opcode) + args
        if fd is None:
            self.s.sendall(msg)
        else:
            self.s.sendmsg([msg], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))])

    def events(self):
        """Reads until the next whole event: (object, opcode, payload)."""
        while True:
            if len(self.buf) >= 8:
                obj, word = struct.unpack_from("<II", self.buf)
                size = word >> 16
                if len(self.buf) >= size:
                    payload = self.buf[8:size]
                    self.buf = self.buf[size:]
                    return obj, word & 0xFFFF, payload
            data = self.s.recv(65536)
            if not data:
                raise SystemExit("the compositor closed the connection")
            self.buf += data


def string(text):
    raw = text.encode() + b"\0"
    return struct.pack("<I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


def main():
    fifo, width, height = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    w = Wire()
    # wl_display.get_registry, then a sync to know all globals are listed.
    w.send(1, 1, struct.pack("<I", 2))
    w.send(1, 0, struct.pack("<I", 3))
    w.next = 4
    globals_ = {}
    while True:
        obj, op, payload = w.events()
        if obj == 2 and op == 0:
            name, n = struct.unpack_from("<II", payload)
            iface = payload[8 : 8 + n - 1].decode()
            globals_[iface] = (name, struct.unpack_from("<I", payload, 8 + n + (-n % 4))[0])
        elif obj == 3 and op == 0:
            break
        elif obj == 1 and op == 0:
            raise SystemExit("wayland error: " + repr(payload))

    def bind(iface, version):
        name, have = globals_[iface]
        ident = w.new()
        w.send(2, 0, struct.pack("<I", name) + string(iface) + struct.pack("<II", min(version, have), ident))
        return ident

    seat = bind("wl_seat", 1)
    keyboards = bind("zwp_virtual_keyboard_manager_v1", 1)
    pointers = bind("zwlr_virtual_pointer_manager_v1", 1)
    keyboard, pointer = w.new(), w.new()
    w.send(keyboards, 0, struct.pack("<II", seat, keyboard))
    w.send(pointers, 0, struct.pack("<II", 0, pointer))
    # The keymap goes in as a file, the descriptor beside the message.
    text = KEYMAP.encode() + b"\0"
    fd = os.memfd_create("keymap")
    os.write(fd, text)
    w.send(keyboard, 0, struct.pack("<II", 1, len(text)), fd=fd)
    os.close(fd)

    def now():
        return int(time.monotonic() * 1000) & 0xFFFFFFFF

    def key(spec):
        parts = spec.split("+")
        mods, last = parts[:-1], parts[-1]
        mask = 0
        for m in mods:
            mask |= MASKS[m]
        for m in mods:
            w.send(keyboard, 1, struct.pack("<III", now(), CODES[m], 1))
        w.send(keyboard, 2, struct.pack("<IIII", mask, 0, 0, 0))
        w.send(keyboard, 1, struct.pack("<III", now(), CODES[last], 1))
        w.send(keyboard, 1, struct.pack("<III", now(), CODES[last], 0))
        for m in reversed(mods):
            w.send(keyboard, 1, struct.pack("<III", now(), CODES[m], 0))
        w.send(keyboard, 2, struct.pack("<IIII", 0, 0, 0, 0))

    def move(x, y):
        w.send(pointer, 1, struct.pack("<IIIII", now(), x, y, width, height))
        w.send(pointer, 4)

    def click(n):
        for _ in range(n):
            w.send(pointer, 2, struct.pack("<III", now(), BTN_LEFT, 1))
            w.send(pointer, 4)
            time.sleep(0.01)
            w.send(pointer, 2, struct.pack("<III", now(), BTN_LEFT, 0))
            w.send(pointer, 4)
            time.sleep(0.07)

    def scroll(n):
        # One notch up: what button 4 of xdotool is, fifteen units of a wheel.
        for _ in range(n):
            w.send(pointer, 5, struct.pack("<I", 0))
            w.send(pointer, 7, struct.pack("<IIii", now(), 0, -15 * 256, -1))
            w.send(pointer, 4)
            time.sleep(0.004)

    # Opened for reading and writing, so that it never ends when a writer does.
    ctl = os.fdopen(os.open(fifo, os.O_RDWR), "r")
    print("ready", flush=True)
    for line in ctl:
        word = line.split()
        if not word:
            continue
        try:
            if word[0] == "key":
                key(word[1])
            elif word[0] == "move":
                move(int(word[1]), int(word[2]))
            elif word[0] == "click":
                click(int(word[1]))
            elif word[0] == "scroll":
                scroll(int(word[1]))
            elif word[0] == "quit":
                break
        except (KeyError, IndexError, ValueError) as e:
            print("not understood:", line.strip(), e, file=sys.stderr, flush=True)


main()
