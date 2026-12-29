"""Real key presses and mouse clicks for checks, on a hidden wlroots screen (sway) only.

A small Wayland client: one keyboard and one mouse the compositor takes for real ones (the
virtual-keyboard and virtual-pointer protocols), so events come to lite as a person's do.
WAYLAND_DISPLAY names the screen; wayland-1, the usual name of a person's own, is refused."""
import array, os, socket, struct, subprocess as sp, tempfile, time

KEYS = {"esc": 1, "backspace": 14, "tab": 15, "enter": 28, "left": 105, "right": 106, "f5": 63, "space": 57, "end": 107,
        **{c: 16 + i for i, c in enumerate("qwertyuiop")}, **{c: 30 + i for i, c in enumerate("asdfghjkl")}, **{c: 44 + i for i, c in enumerate("zxcvbnm")}}
MODS = {"shift": (42, 1), "ctrl": (29, 4), "alt": (56, 8)}


class Input:
    def __init__(self, w=1280, h=720, layout=("gb", "mac")):
        d = os.environ.get("WAYLAND_DISPLAY", "")
        assert d and d not in ("wayland-0", "wayland-1"), f"not on a person's own screen ({d!r})"
        self.w, self.h, self.n, self.at = w, h, 2, (0, 0)
        self.s = socket.socket(socket.AF_UNIX); self.s.connect(os.environ["XDG_RUNTIME_DIR"] + "/" + d); self.s.settimeout(2)
        # Confirm the connected Wayland compositor is genuinely headless before sending input.
        pid = struct.unpack("3i", self.s.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i")))[0]
        env_headless = False
        try:
            with open(f"/proc/{pid}/environ", "rb") as ef:
                env_headless = b"WLR_BACKENDS=headless" in ef.read().split(b"\0")
                assert env_headless, f"refusing non-headless Wayland compositor pid={pid} ({d})"
        except PermissionError:
            pass
        reg = self.new(); self.send(1, 1, struct.pack("I", reg)); names, outs = self.sync(reg)
        if not env_headless:
            # Hardened sway hides /proc/<pid>/environ (0400 root); verify via wl_output v4 names.
            out_names = self._output_names(reg, outs)
            assert out_names and all(n.startswith("HEADLESS-") for n in out_names), (
                f"refusing non-headless Wayland outputs {out_names!r} on {d} (pid={pid})"
            )
        def bind(iface):
            i, b = self.new(), iface.encode() + b"\0"
            self.send(reg, 0, struct.pack("II", names[iface], len(b)) + b.ljust(-(-len(b) // 4) * 4, b"\0") + struct.pack("II", 1, i)); return i
        seat = bind("wl_seat")
        pm = bind("zwlr_virtual_pointer_manager_v1"); self.p = self.new(); self.send(pm, 0, struct.pack("II", seat, self.p))
        km = bind("zwp_virtual_keyboard_manager_v1"); self.k = self.new(); self.send(km, 0, struct.pack("II", seat, self.k))
        t = sp.run(["xkbcli", "compile-keymap", "--layout", layout[0], "--variant", layout[1]], capture_output=True, check=True).stdout + b"\0"
        with tempfile.TemporaryFile() as f:
            f.write(t); f.flush(); self.send(self.k, 0, struct.pack("II", 1, len(t)), f.fileno()); self.sync()
        time.sleep(.3)

    def new(self): self.n += 1; return self.n - 1
    def ms(self): return int(time.monotonic() * 1000) & 0xffffffff
    def send(self, obj, op, args=b"", fd=None):
        m = struct.pack("II", obj, (len(args) + 8) << 16 | op) + args
        self.s.sendmsg([m], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))] if fd is not None else [])

    def _output_names(self, reg, outs):
        if not outs:
            return []
        ids = {}
        for gname, gver in outs:
            i = self.new()
            b = b"wl_output\0"
            self.send(reg, 0, struct.pack("II", gname, len(b)) + b.ljust(-(-len(b) // 4) * 4, b"\0") + struct.pack("II", min(gver, 4), i))
            ids[i] = None
        cb = self.new(); self.send(1, 0, struct.pack("I", cb)); buf = b""
        while True:
            while len(buf) >= 8:
                obj, x = struct.unpack("II", buf[:8]); size, op = x >> 16, x & 0xffff
                if len(buf) < size: break
                a, buf = buf[8:size], buf[size:]
                if obj == 1 and op == 0: raise OSError("Wayland: " + repr(a))
                if obj in ids and op == 4:
                    l = struct.unpack("I", a[:4])[0]
                    ids[obj] = a[4:3 + l].decode(errors="replace")
                if obj == cb:
                    return [v for v in ids.values() if v]
            chunk = self.s.recv(65536)
            if not chunk:
                raise OSError("Wayland compositor disconnected")
            buf += chunk

    def sync(self, reg=0):
        """Wait until the compositor has done all of it; the names it offered on `reg`."""
        cb = self.new(); self.send(1, 0, struct.pack("I", cb)); buf, names, outs = b"", {}, []
        while True:
            while len(buf) >= 8:
                obj, x = struct.unpack("II", buf[:8]); size, op = x >> 16, x & 0xffff
                if len(buf) < size: break
                a, buf = buf[8:size], buf[size:]
                if obj == 1 and op == 0: raise OSError("Wayland: " + repr(a))
                if obj == reg and op == 0:
                    n, l = struct.unpack("II", a[:8])
                    iface = a[8:7 + l].decode()
                    ver = struct.unpack("I", a[8 + (-(-l // 4) * 4):12 + (-(-l // 4) * 4)])[0]
                    names[iface] = n
                    if iface == "wl_output":
                        outs.append((n, ver))
                if obj == cb: return (names, outs) if reg else names
            chunk = self.s.recv(65536)
            if not chunk:
                raise OSError("Wayland compositor disconnected")
            buf += chunk

    def key(self, combo, caps=False):
        """"ctrl+t", "ctrl+shift+tab", "a": pressed and let go, modifiers first; `caps`: with Caps Lock on."""
        *mods, k = combo.split("+"); mask, lock = 0, 2 * caps
        for m in mods:
            mask |= MODS[m][1]; self.send(self.k, 1, struct.pack("III", self.ms(), MODS[m][0], 1)); self.send(self.k, 2, struct.pack("IIII", mask, 0, lock, 0))
        for st in (1, 0): self.send(self.k, 1, struct.pack("III", self.ms(), KEYS[k], st)); self.sync(); time.sleep(.03)
        for m in reversed(mods):
            mask &= ~MODS[m][1]; self.send(self.k, 1, struct.pack("III", self.ms(), MODS[m][0], 0)); self.send(self.k, 2, struct.pack("IIII", mask, 0, lock, 0))
        if caps: self.send(self.k, 2, struct.pack("IIII", 0, 0, 0, 0))
        self.sync(); time.sleep(.2)

    def type(self, words):
        for c in words: self.key({" ": "space"}.get(c, c))

    def move(self, x, y):
        self.send(self.p, 1, struct.pack("IIIII", self.ms(), int(x), int(y), self.w, self.h)); self.send(self.p, 4); self.sync(); time.sleep(.05)

    def press(self, x, y, dx=0):
        """One press that slips `dx` pixels before the button is let go."""
        self.move(x - 3, y); self.move(x, y)
        self.send(self.p, 2, struct.pack("III", self.ms(), 0x110, 1)); self.send(self.p, 4); self.sync(); time.sleep(.05)
        for i in range(dx): self.move(x + i + 1, y)
        self.send(self.p, 2, struct.pack("III", self.ms(), 0x110, 0)); self.send(self.p, 4); self.sync(); time.sleep(.3)

    def click(self, x, y, times=1, button=0x110):
        self.move(x - 3, y); self.move(x, y)
        for _ in range(times):
            for st in (1, 0): self.send(self.p, 2, struct.pack("III", self.ms(), button, st)); self.send(self.p, 4); self.sync(); time.sleep(.06)
        time.sleep(.25)
