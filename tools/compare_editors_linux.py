"""Opens the same folder and file in each editor, in turns, and measures it.

    sudo python3 tools/compare_editors_linux.py ROUNDS lightline vscode zed rscode
    (ROUNDS 0: one look at each, with a picture)

Used once, for the Linux part of docs/EDITOR_COMPARISON.md. Without a graphics
card Zed and RSCode look worse than they are, so don't quote it as fair.

It needs root, Xvfb, numpy, Pillow and a user "bench" that nothing else uses
(everything that user runs is ended). The unpacked editors go in /opt/bench:
lightline/lightline, vscode/code, zed/libexec/zed-editor and rscode/rscode. On a
machine without a graphics card, mesa-vulkan-drivers draws for the last two.

Every editor runs as the user "bench", without a network, on a virtual screen
whose pixels are read straight from Xvfb's memory. Times are from starting the
program:
  window  the first time anything of the editor is on the screen
  ready   the last big change of the picture: the file is there and settled
Memory is the PSS of all its processes, so shared pages count once. Idle is
the CPU time of all its processes over 10 s, in % of one core.
"""
import json, mmap, os, pwd, shutil, statistics, subprocess, sys, time
import numpy as np

W, H, DISPLAY = 1280, 800, ":83"
HERE = "/tmp/compare-editors"  # pictures, logs and results.json
os.makedirs(HERE, exist_ok=True)
UID = pwd.getpwnam("bench").pw_uid
HOME = "/home/bench/run"
SETTLE, WATCH = 8, 10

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

CODE_SETTINGS = {
    "telemetry.telemetryLevel": "off", "update.mode": "none", "extensions.autoUpdate": False,
    "workbench.startupEditor": "none", "security.workspace.trust.enabled": False,
    "workbench.enableExperiments": False, "chat.disableAIFeatures": True, "git.autofetch": False}


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text if isinstance(text, str) else json.dumps(text))


def prepare(name):
    """A new home with the project, and the editor set to be quiet."""
    home = f"{HOME}/{name}"
    shutil.rmtree(home, ignore_errors=True)
    folder, file = f"{home}/project", f"{home}/project/main.rs"
    write(file, CODE)
    if name == "lightline":
        write(f"{home}/.config/lightline/session.json", {"root": folder, "active": 0, "tabs": [{"path": file}]})
        command = ["/opt/bench/lightline/lightline"]
    elif name in ("vscode", "rscode"):
        user = f"{home}/data"
        write(f"{user}/User/settings.json", CODE_SETTINGS)
        exe = "/opt/bench/vscode/code" if name == "vscode" else "/opt/bench/rscode/rscode"
        command = [exe, "--user-data-dir", user, "--extensions-dir", f"{home}/ext"]
        command += ["--no-sandbox"] if name == "vscode" else []
        command += [folder, file]
    else:
        write(f"{home}/.config/zed/settings.json", {
            "telemetry": {"diagnostics": False, "metrics": False}, "auto_update": False,
            "enable_language_server": False, "disable_ai": True, "session": {"trust_all_worktrees": True}})
        command = ["/opt/bench/zed/libexec/zed-editor", folder, file]
    subprocess.run(["chown", "-R", "bench:bench", home], check=True)
    return home, command


def start(home, command):
    os.makedirs(f"{home}/rt", mode=0o700, exist_ok=True)
    os.chown(f"{home}/rt", UID, UID)
    env = ["env", "-i", "PATH=/usr/bin:/bin", f"HOME={home}", f"XDG_RUNTIME_DIR={home}/rt", f"DISPLAY={DISPLAY}",
           "LANG=C.UTF-8", "ZED_ALLOW_EMULATED_GPU=1", "GPUI_ALLOW_EMULATED_GPU=1"]
    log = open(f"{HERE}/last.log", "w")
    return subprocess.Popen(["unshare", "-n", "--", "setpriv", "--reuid", "bench", "--regid", "bench", "--clear-groups",
                             *env, *command], stdout=log, stderr=log, stdin=subprocess.DEVNULL, cwd=home)


def processes():
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if os.stat(f"/proc/{pid}").st_uid == UID:
                found.append(int(pid))
        except OSError:
            pass
    return found


def read(pid, what):
    try:
        with open(f"/proc/{pid}/{what}") as f:
            return f.read()
    except OSError:
        return ""


def memory():
    total = 0
    for pid in processes():
        total += sum(int(l.split()[1]) for l in read(pid, "smaps_rollup").splitlines() if l.startswith("Pss:"))
    return total / 1024


def cpu():
    total = 0
    for pid in processes():
        stat = read(pid, "stat")
        if stat:
            rest = stat[stat.rindex(")") + 2:].split()
            total += int(rest[11]) + int(rest[12])
    return total / os.sysconf("SC_CLK_TCK")


def stop():
    """Ends what runs as "bench": only this test uses that user."""
    for signal in ("-TERM", "-KILL"):
        for _ in range(20):
            if not processes():
                return
            subprocess.run(["pkill", signal, "-u", "bench"])
            time.sleep(.1)


class Screen:
    def __init__(self):
        self.dir = f"{HERE}/fb"
        os.makedirs(self.dir, exist_ok=True)
        self.xvfb = subprocess.Popen(["Xvfb", DISPLAY, "-screen", "0", f"{W}x{H}x24", "-nolisten", "tcp", "-ac",
                                      "-fbdir", self.dir], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.5)
        self.file = open(f"{self.dir}/Xvfb_screen0", "rb")
        self.map = mmap.mmap(self.file.fileno(), 0, prot=mmap.PROT_READ)
        self.offset = len(self.map) - W * H * 4

    def look(self):
        return np.frombuffer(self.map, np.uint32, W * H, self.offset).reshape(H, W)[::2, ::2] & 0xFFFFFF

    def picture(self, path):
        from PIL import Image
        a = np.frombuffer(self.map, np.uint8, W * H * 4, self.offset).reshape(H, W, 4)
        Image.fromarray(a[:, :, 2::-1].copy()).save(path)

    def end(self):
        self.xvfb.terminate()
        self.xvfb.wait()


def measure(screen, name, home, command, picture=None):
    stop()
    time.sleep(.5)
    last = screen.look().copy()
    size = last.size
    began = time.monotonic()
    start(home, command)
    window = ready = None
    while True:
        now = time.monotonic() - began
        new = screen.look().copy()
        part = np.count_nonzero(new != last) / size
        if part:
            if window is None and part > .02:
                window = now
            if part > .003:          # more than a caret or a small icon
                ready = now
            last = new
        if now > 45 or (ready and now - ready > SETTLE):
            break
        time.sleep(.004)
    got = {"window": window, "ready": ready, "memory": memory(), "processes": len(processes())}
    before, t = cpu(), time.monotonic()
    time.sleep(WATCH)
    got["idle"] = (cpu() - before) / (time.monotonic() - t) * 100
    if picture:
        screen.picture(picture)
    stop()
    return got


def main():
    rounds, names = int(sys.argv[1]), sys.argv[2:]
    screen = Screen()
    results = {name: [] for name in names}
    try:
        made = {name: prepare(name) for name in names}
        if not rounds:
            for name in names:
                print(name, measure(screen, name, *made[name], picture=f"{HERE}/{name}.png"), flush=True)
                shutil.copy(f"{HERE}/last.log", f"{HERE}/{name}.log")
            return
        for n in range(rounds + 1):      # the first round fills the caches and isn't counted
            for name in names:
                got = measure(screen, name, *made[name], picture=f"{HERE}/{name}-{n}.png")
                print(n, name, {k: v and round(v, 3) for k, v in got.items()}, flush=True)
                if n:
                    results[name].append(got)
        json.dump(results, open(f"{HERE}/results.json", "w"))
        for name in names:
            print(name, *(f"{k} {statistics.median(r[k] for r in results[name]):.2f} "
                          f"({min(r[k] for r in results[name]):.2f}-{max(r[k] for r in results[name]):.2f})"
                          for k in ("window", "ready", "memory", "idle", "processes")), sep="  ")
    finally:
        stop()
        screen.end()


main()
