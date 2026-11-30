"""Send real keyboard events to an isolated Xvfb test window."""
import ctypes
import sys
import time


def main():
    window, *keys = sys.argv[1:]
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XSetInputFocus.argtypes = [
        ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong,
    ]
    x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
    x11.XStringToKeysym.restype = ctypes.c_ulong
    x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XKeysymToKeycode.restype = ctypes.c_uint
    x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    xtest.XTestFakeKeyEvent.argtypes = [
        ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong,
    ]

    display = x11.XOpenDisplay(None)
    if not display:
        raise SystemExit("could not open the smoke test display")
    x11.XSetInputFocus(display, int(window, 16), 1, 0)
    x11.XSync(display, 0)
    time.sleep(0.25)
    for key in keys:
        code = x11.XKeysymToKeycode(display, x11.XStringToKeysym(key.encode()))
        if not code:
            raise SystemExit(f"unknown X11 key {key}")
        for pressed in (1, 0):
            if not xtest.XTestFakeKeyEvent(display, code, pressed, 0):
                raise SystemExit(f"failed to send X11 key {key}")
            x11.XSync(display, 0)
            time.sleep(0.18)


if __name__ == "__main__":
    main()
