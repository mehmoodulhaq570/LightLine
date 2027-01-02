"""Opens the same Rust file in several editors, in turns, and measures each. Windows only.

usage: python -I tools/compare_editors.py RUNS FOLDER
   eg: python -I tools/compare_editors.py 10 C:/editors

It takes over the screen: run it on GitHub (.github/workflows/compare-editors.yml),
not on a PC in use. FOLDER holds lightline.exe and the unpacked portable
versions of the others: vscode, sublime and notepad++. numpy and Pillow are needed.

Times are from starting the program until the screen shows it:
  window  the first time anything of the editor is there
  ready   the last big change of the picture: the file is there and settled
Memory is the private working set of all the editor's processes, as in Task
Manager. "Reserved" beside it (private bytes) also counts what Windows has moved
out of memory. Both leave out the code of the program and of the system, for
every editor alike. Idle is the processor time of all the
processes over 10 s, in % of one core. Both are taken 20 s after the start, when
the first background work is done. LightLine and the others open the folder and
the file; Notepad++ only the file.
Every editor gets the same window size, a fresh profile, no updates and no
telemetry. The first round warms the caches and isn't counted.
"""
import ctypes as C, json, os, shutil, statistics, sys, time
from ctypes import wintypes as W

import numpy as np
from PIL import Image

SIZE = (0, 0, 1000, 700)
SETTLE, REST, IDLE, LIMIT = 6, 20, 10, 45

u = C.WinDLL("user32", use_last_error=True)
g = C.WinDLL("gdi32", use_last_error=True)
k = C.WinDLL("kernel32", use_last_error=True)
u.SetProcessDpiAwarenessContext.argtypes = [C.c_void_p]
u.SetProcessDpiAwarenessContext(C.c_void_p(-4))


class SI(C.Structure):
    _fields_ = [("cb", W.DWORD), ("r", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR),
                ("x", W.DWORD * 7), ("flags", W.DWORD), ("show", W.WORD), ("cb2", W.WORD),
                ("r2", C.c_void_p), ("h", W.HANDLE * 3)]


class PI(C.Structure):
    _fields_ = [("process", W.HANDLE), ("thread", W.HANDLE), ("pid", W.DWORD), ("tid", W.DWORD)]


class Accounting(C.Structure):
    _fields_ = [("user", C.c_longlong), ("kernel", C.c_longlong), ("u2", C.c_longlong), ("k2", C.c_longlong),
                ("faults", W.DWORD), ("total", W.DWORD), ("active", W.DWORD), ("ended", W.DWORD)]


class Pids(C.Structure):
    _fields_ = [("assigned", W.DWORD), ("count", W.DWORD), ("pid", C.c_size_t * 256)]


class Memory(C.Structure):  # PROCESS_MEMORY_COUNTERS_EX2
    _fields_ = [("cb", W.DWORD), ("faults", W.DWORD), ("sizes", C.c_size_t * 8), ("private_usage", C.c_size_t),
                ("private_working_set", C.c_size_t), ("shared_commit", C.c_ulonglong)]


class Bitmap(C.Structure):  # BITMAPINFOHEADER
    _fields_ = [("size", W.DWORD), ("w", W.LONG), ("h", W.LONG), ("planes", W.WORD), ("bits", W.WORD),
                ("rest", W.DWORD * 6)]


ENUM = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
for f, res, args in [
    (u.EnumWindows, W.BOOL, [ENUM, W.LPARAM]),
    (u.PostMessageW, W.BOOL, [W.HWND, W.UINT, W.WPARAM, W.LPARAM]),
    (u.GetWindowThreadProcessId, W.DWORD, [W.HWND, C.POINTER(W.DWORD)]),
    (u.IsWindowVisible, W.BOOL, [W.HWND]),
    (u.GetWindowTextW, C.c_int, [W.HWND, W.LPWSTR, C.c_int]),
    (u.GetWindowRect, W.BOOL, [W.HWND, C.POINTER(W.RECT)]),
    (u.SetWindowPos, W.BOOL, [W.HWND, W.HWND, C.c_int, C.c_int, C.c_int, C.c_int, W.UINT]),
    (u.ShowWindow, W.BOOL, [W.HWND, C.c_int]),
    (u.GetDC, W.HDC, [W.HWND]),
    (g.CreateCompatibleDC, W.HDC, [W.HDC]),
    (g.CreateDIBSection, W.HBITMAP, [W.HDC, C.c_void_p, W.UINT, C.POINTER(C.c_void_p), W.HANDLE, W.DWORD]),
    (g.SelectObject, W.HGDIOBJ, [W.HDC, W.HGDIOBJ]),
    (g.BitBlt, W.BOOL, [W.HDC, C.c_int, C.c_int, C.c_int, C.c_int, W.HDC, C.c_int, C.c_int, W.DWORD]),
    (k.CreateJobObjectW, W.HANDLE, [C.c_void_p, W.LPCWSTR]),
    (k.AssignProcessToJobObject, W.BOOL, [W.HANDLE, W.HANDLE]),
    (k.TerminateJobObject, W.BOOL, [W.HANDLE, W.UINT]),
    (k.QueryInformationJobObject, W.BOOL, [W.HANDLE, C.c_int, C.c_void_p, W.DWORD, C.c_void_p]),
    (k.CreateProcessW, W.BOOL, [W.LPCWSTR, W.LPWSTR, C.c_void_p, C.c_void_p, W.BOOL, W.DWORD,
                                C.c_void_p, W.LPCWSTR, C.POINTER(SI), C.POINTER(PI)]),
    (k.ResumeThread, W.DWORD, [W.HANDLE]),
    (k.OpenProcess, W.HANDLE, [W.DWORD, W.BOOL, W.DWORD]),
    (k.K32GetProcessMemoryInfo, W.BOOL, [W.HANDLE, C.c_void_p, W.DWORD]),
    (k.CloseHandle, W.BOOL, [W.HANDLE]),
]:
    f.restype, f.argtypes = res, args

CODE = "use std::collections::HashMap;\n\n" + "".join(
    """/// Function number %d, which adds up what it is given.
fn number_%d(values: &[u32], names: &HashMap<String, u32>) -> Option<u32> {
    let mut total = %d;
    for value in values.iter().filter(|value| **value > 3) {
        total += value * 2; // twice
    }
    names.get("total").map(|extra| total + extra)
}

""" % (n, n, n) for n in range(330))


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text if isinstance(text, str) else json.dumps(text))
    return path


class Screen:
    def __init__(self):
        self.w, self.h = u.GetSystemMetrics(0), u.GetSystemMetrics(1)
        self.screen, self.dc, bits = u.GetDC(None), g.CreateCompatibleDC(None), C.c_void_p()
        head = Bitmap(C.sizeof(Bitmap), self.w, -self.h, 1, 32)
        g.SelectObject(self.dc, g.CreateDIBSection(self.dc, C.byref(head), 0, C.byref(bits), None, 0))
        self.pixels = np.frombuffer((C.c_uint32 * (self.w * self.h)).from_address(bits.value), np.uint32)
        self.pixels = self.pixels.reshape(self.h, self.w)

    def look(self):
        assert g.BitBlt(self.dc, 0, 0, self.w, self.h, self.screen, 0, 0, 0x00CC0020)
        g.GdiFlush()
        return self.pixels[::2, ::2] & 0xFFFFFF

    def picture(self, path):
        self.look()
        Image.fromarray(self.pixels.view(np.uint8).reshape(self.h, self.w, 4)[:, :, 2::-1].copy()).save(path)

    def calm(self):
        """Waits until nothing has moved for a second."""
        last, since = self.look(), time.perf_counter()
        began = since
        while time.perf_counter() - since < 1 and time.perf_counter() - began < 15:
            time.sleep(.05)
            new = self.look()
            if np.count_nonzero(new != last) > last.size * .001:
                last, since = new, time.perf_counter()


class Running:
    """A program and everything it starts, in one job."""

    def __init__(self, command, env, folder):
        self.job = k.CreateJobObjectW(None, None)
        block = C.create_unicode_buffer("".join(f"{a}={b}\0" for a, b in sorted(env.items())) + "\0")
        line = C.create_unicode_buffer(" ".join(f'"{part}"' for part in command))
        si, pi = SI(cb=C.sizeof(SI)), PI()
        self.began = time.perf_counter()
        # Suspended, so it can't start another process before it is in the job.
        assert k.CreateProcessW(command[0], line, None, None, False, 0x404, block, folder,
                                C.byref(si), C.byref(pi)), C.get_last_error()
        assert k.AssignProcessToJobObject(self.job, pi.process), C.get_last_error()
        k.ResumeThread(pi.thread)
        k.CloseHandle(pi.thread)
        k.CloseHandle(pi.process)

    def pids(self):
        got = Pids()
        assert k.QueryInformationJobObject(self.job, 3, C.byref(got), C.sizeof(got), None), C.get_last_error()
        return list(got.pid[:got.count])

    def cpu(self):
        got = Accounting()
        assert k.QueryInformationJobObject(self.job, 1, C.byref(got), C.sizeof(got), None), C.get_last_error()
        return (got.user + got.kernel) / 1e7

    def memory(self):
        working = reserved = 0
        for pid in self.pids():
            process, got = k.OpenProcess(0x1000, False, pid), Memory(cb=C.sizeof(Memory))
            if process:
                assert k.K32GetProcessMemoryInfo(process, C.byref(got), C.sizeof(got)), C.get_last_error()
                working += got.private_working_set
                reserved += got.private_usage
                k.CloseHandle(process)
        return working / 1024 / 1024, reserved / 1024 / 1024

    def windows(self):
        """Its visible windows, biggest first: (area, handle, rectangle, title)."""
        pids, found = set(self.pids()), []

        def visit(hwnd, _):
            owner, r, title = W.DWORD(), W.RECT(), C.create_unicode_buffer(200)
            u.GetWindowThreadProcessId(hwnd, C.byref(owner))
            if owner.value in pids and u.IsWindowVisible(hwnd):
                u.GetWindowRect(hwnd, C.byref(r))
                u.GetWindowTextW(hwnd, title, 200)
                w, h = r.right - r.left, r.bottom - r.top
                if w > 100 and h > 100:
                    found.append((w * h, hwnd, (r.left, r.top, w, h), title.value))
            return True

        u.EnumWindows(ENUM(visit), 0)
        return sorted(found, reverse=True)

    def close(self, ask=False):
        if ask:  # as a user would, so that it remembers its window
            for _, hwnd, _, _ in self.windows():
                u.PostMessageW(hwnd, 0x10, 0, 0)
            until = time.perf_counter() + 10
            while self.pids() and time.perf_counter() < until:
                time.sleep(.1)
        k.TerminateJobObject(self.job, 0)
        while self.pids():
            time.sleep(.05)
        k.CloseHandle(self.job)


def editors(folder, root):
    """name: (command, its own environment)"""
    project = os.path.join(root, "project")
    file = write(os.path.join(project, "main.rs"), CODE)
    home = lambda name: os.path.join(root, name)
    write(os.path.join(home("LightLine"), "Roaming", "LightLine", "session.json"),
          {"root": project, "active": 0, "tabs": [{"path": file}]})
    write(os.path.join(home("VS Code"), "data", "User", "settings.json"), {
        "telemetry.telemetryLevel": "off", "update.mode": "none", "extensions.autoUpdate": False,
        "workbench.startupEditor": "none", "security.workspace.trust.enabled": False,
        "workbench.enableExperiments": False, "chat.disableAIFeatures": True})
    sublime, npp = os.path.join(folder, "sublime"), os.path.join(folder, "notepad++")
    # "Data" beside the program makes Sublime Text portable.
    write(os.path.join(sublime, "Data", "Packages", "User", "Preferences.sublime-settings"),
          {"update_check": False, "hot_exit": "disabled", "remember_open_files": False})
    return {
        "LightLine": [os.path.join(folder, "lightline.exe")],
        "Notepad++": [os.path.join(npp, "notepad++.exe"), "-multiInst", "-nosession", file],
        "Sublime Text": [os.path.join(sublime, "sublime_text.exe"), project, file],
        "VS Code": [os.path.join(folder, "vscode", "Code.exe"), "--user-data-dir",
                    os.path.join(home("VS Code"), "data"), "--extensions-dir",
                    os.path.join(home("VS Code"), "extensions"), project, file],
    }


def environment(root, name):
    """No tools on PATH: no editor finds a language server or Git."""
    env = {a: b for a, b in os.environ.items() if a.upper() in (
        "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "TEMP", "TMP", "USERNAME", "COMPUTERNAME", "PROGRAMDATA",
        "PROGRAMFILES", "PROGRAMFILES(X86)", "COMMONPROGRAMFILES", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE",
        "OS", "HOMEDRIVE", "HOMEPATH", "PUBLIC", "SESSIONNAME")}
    windir = env.get("SystemRoot") or env.get("SYSTEMROOT")
    env["PATH"] = f"{windir}\\System32;{windir}"
    for variable, part in (("APPDATA", "Roaming"), ("LOCALAPPDATA", "Local"), ("USERPROFILE", "")):
        env[variable] = os.path.join(root, name, part).rstrip("\\")
        os.makedirs(env[variable], exist_ok=True)
    return env


def prepare(command, env, root):
    """Starts it once and gives it the window size that the others have."""
    program = Running(command, env, root)
    time.sleep(12)
    for _, hwnd, _, title in program.windows()[:1]:
        u.SetWindowPos(hwnd, None, *SIZE, 0x14)
        time.sleep(1)
    program.close(ask=True)


def measure(screen, command, env, root, picture):
    screen.calm()
    last = screen.look()
    window = ready = None
    program = Running(command, env, root)
    while True:
        new = screen.look()
        now = time.perf_counter() - program.began
        part = np.count_nonzero(new != last) / last.size
        if part:
            if window is None and part > .02:
                window = now
            if part > .003:  # more than a caret or a small icon
                ready = now
            last = new
        if now > LIMIT or (ready and now - ready > SETTLE):
            break
        time.sleep(.002)
    time.sleep(max(0, program.began + REST - time.perf_counter()))
    got = {"window": window, "ready": ready, "processes": len(program.pids())}
    got["memory"], got["reserved"] = program.memory()
    before, began = program.cpu(), time.perf_counter()
    time.sleep(IDLE)
    got["idle"] = (program.cpu() - before) / (time.perf_counter() - began) * 100
    got["size"], got["title"] = (program.windows() or [(0, 0, None, None)])[0][2:]
    screen.picture(picture)
    program.close()
    return got


def main():
    runs, folder = int(sys.argv[1]), os.path.abspath(sys.argv[2])
    root = os.path.join(folder, "run")
    shutil.rmtree(root, ignore_errors=True)
    pictures = os.path.join(folder, "pictures")
    os.makedirs(pictures, exist_ok=True)
    # No fading in of windows, and nothing else on the screen.
    u.SystemParametersInfoW(0x1043, 0, None, 0)  # SPI_SETCLIENTAREAANIMATION
    u.SystemParametersInfoW(0x49, 8, C.byref((C.c_int * 2)(8, 0)), 0)  # SPI_SETANIMATION
    u.EnumWindows(ENUM(lambda hwnd, _: bool(u.IsWindowVisible(hwnd) and u.ShowWindow(hwnd, 6)) or True), 0)
    screen = Screen()
    print(f"screen {screen.w} x {screen.h}, {os.cpu_count()} cores")
    screen.picture(os.path.join(pictures, "empty.png"))
    commands = editors(folder, root)
    env = {name: environment(root, name) for name in commands}
    for name, command in commands.items():
        prepare(command, env[name], root)
    results = {name: [] for name in commands}
    for run in range(runs + 1):
        for name, command in commands.items():
            got = measure(screen, command, env[name], root, os.path.join(pictures, f"{name}-{run}.png"))
            print(run, name, {a: round(b, 3) if isinstance(b, float) else b for a, b in got.items()}, flush=True)
            if run:
                results[name].append(got)
    write(os.path.join(pictures, "results.json"), results)

    def middle(name, what, digits):
        values = [got[what] for got in results[name]]
        if None in values:
            return "not seen"
        return f"{statistics.median(values):.{digits}f} ({min(values):.{digits}f}–{max(values):.{digits}f})"

    table = ["| Median (min–max) | Window, s | File ready, s | Memory, MB | Reserved, MB | Idle, % of a core | Processes |",
             "| --- | --- | --- | --- | --- | --- | --- |"]
    for name in commands:
        table.append(f"| {name} | " + " | ".join(middle(name, what, digits) for what, digits in (
            ("window", 2), ("ready", 2), ("memory", 0), ("reserved", 0), ("idle", 2), ("processes", 0))) + " |")
    write(os.path.join(pictures, "table.md"), "\n".join(table) + "\n")
    print("\n".join(table))


main()
