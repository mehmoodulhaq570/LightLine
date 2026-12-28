import os, re, statistics, subprocess, sys, tempfile, time
exes = dict(a.split("=") for a in sys.argv[1:]); got = {n: {} for n in exes}; order = {n: [] for n in exes}
for round_ in range(9):
    for name, exe in exes.items():
        with tempfile.TemporaryDirectory() as home:
            began = time.monotonic()
            p = subprocess.Popen([os.path.abspath(exe)], env=dict(os.environ, HOME=home, LIGHTLINE_MARKS="1"), stderr=subprocess.PIPE, text=True)
            for line in p.stderr:
                m = re.match(r"MARK (.+) ([\d.]+)$", line.strip())
                if m:
                    if round_: got[name].setdefault(m[1], []).append(float(m[2]))
                    if m[1] not in order[name]: order[name].append(m[1])
                    if m[1] == "painted": break
            p.kill(); p.wait()
for name in exes:
    print("== %s" % name)
    for what in order[name]:
        v = got[name].get(what) or [0]
        print("| %s | %.1f (%.1f-%.1f) |" % (what, statistics.median(v), min(v), max(v)))
