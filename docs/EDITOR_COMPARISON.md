# LightLine beside other editors

Every test we ran that compares LightLine with other editors: how long they take to show a file, and what they use with it open.

**Short answer:** on Windows, LightLine shows a 2,973-line Rust file in 0.16 s. Notepad++ takes 0.41 s, Sublime Text 0.46 s and VS Code 2.56 s. It uses 8 MB of memory with the file open; the others use 16, 38 and 897 MB. These are the numbers on [the website](https://mehmoodulhaq570.github.io/LightLine/#speed).

Compare the editors with each other. The times aren't those of your PC.

## Windows

2 January 2027: LightLine 0.23.0, Notepad++ 8.9.9.1, Sublime Text 4215, VS Code 1.151.1.

### Both runs together, 20 starts

| Median (min–max) | Window appears, s | File is ready, s | Memory, MB | Reserved, MB | Idle, % of a core | Processes |
| --- | --- | --- | --- | --- | --- | --- |
| LightLine | 0.12 (0.09–0.13) | 0.16 (0.13–0.19) | 8 | 9 | 0.00 (0.00–0.16) | 1 |
| Notepad++ | 0.36 (0.33–0.50) | 0.41 (0.38–0.53) | 16 | 19 | 0.08 (0.00–0.47) | 1 |
| Sublime Text | 0.24 (0.20–0.28) | 0.46 (0.30–0.56) | 38 (37–41) | 44 (42–47) | 0.00 | 3 |
| VS Code | 0.35 (0.32–0.42) | 2.56 (2.44–3.21) | 897 (792–984) | 1,226 (1,131–1,333) | 0.16 (0.00–2.50) | 10 |

| Download, zip version | LightLine | Notepad++ | Sublime Text | VS Code |
| --- | --- | --- | --- | --- |
| MB | 8 | 8 | 27 | 348 |

LightLine was first in both runs, with the same medians. Sublime Text and Notepad++ changed places in the second run, so which of them shows a file sooner isn't settled. When idle, there is no real difference between the four.

### First run, 10 starts

[Run 53284197739](https://github.com/mehmoodulhaq570/LightLine/actions/runs/53284197739)

| Median (min–max) | Window appears, s | File is ready, s | Memory, MB | Reserved, MB | Idle, % of a core | Processes |
| --- | --- | --- | --- | --- | --- | --- |
| LightLine | 0.12 (0.09–0.13) | 0.16 (0.14–0.17) | 8 | 9 | 0.00 (0.00–0.16) | 1 |
| Notepad++ | 0.38 (0.36–0.50) | 0.45 (0.41–0.53) | 16 | 19 | 0.16 (0.00–0.47) | 1 |
| Sublime Text | 0.23 (0.20–0.28) | 0.31 (0.30–0.56) | 37 (37–39) | 43 (42–44) | 0.00 | 3 |
| VS Code | 0.35 (0.32–0.38) | 2.56 (2.44–2.67) | 825 (792–984) | 1,172 (1,131–1,322) | 0.08 (0.00–0.31) | 10 |

### Second run, 10 starts

[Run 53286819037](https://github.com/mehmoodulhaq570/LightLine/actions/runs/53286819037)

| Median (min–max) | Window appears, s | File is ready, s | Memory, MB | Reserved, MB | Idle, % of a core | Processes |
| --- | --- | --- | --- | --- | --- | --- |
| LightLine | 0.12 (0.09–0.13) | 0.16 (0.13–0.19) | 8 | 9 | 0.00 (0.00–0.16) | 1 |
| Notepad++ | 0.34 (0.33–0.36) | 0.39 (0.38–0.41) | 16 | 19 | 0.00 (0.00–0.31) | 1 |
| Sublime Text | 0.25 (0.23–0.28) | 0.48 (0.31–0.52) | 40 (38–41) | 45 (43–47) | 0.00 | 3 |
| VS Code | 0.36 (0.33–0.42) | 2.57 (2.50–3.21) | 952 (804–982) | 1,279 (1,145–1,333) | 0.16 (0.00–2.50) | 10 |

### Trial, 5 starts

[Run 53283079923](https://github.com/mehmoodulhaq570/LightLine/actions/runs/53283079923), the first version of the script. It measured memory and idle time right after the start, while VS Code was still working. The later runs wait 20 s, so this one isn't counted above.

| Median (min–max) | Window appears, s | File is ready, s | Memory, MB | Idle, % of a core | Processes |
| --- | --- | --- | --- | --- | --- |
| LightLine | 0.12 (0.09–0.20) | 0.14 (0.13–0.31) | 8 | 0.00 (0.00–0.16) | 1 |
| Notepad++ | 0.33 (0.32–0.36) | 0.38 (0.36–0.41) | 16 | 0.16 (0.00–0.16) | 1 |
| Sublime Text | 0.20 (0.19–0.23) | 0.33 (0.30–0.50) | 40 (39–41) | 0.00 | 3 |
| VS Code | 0.36 (0.34–0.37) | 2.44 (2.40–2.52) | 806 (787–963) | 3.28 (1.72–3.91) | 10 |

### How it was measured

- [`tools/compare_editors.py`](../tools/compare_editors.py) on GitHub's `windows-latest` runner: 4 cores, a 1024 × 768 screen, no graphics card. Run it again with `gh workflow run compare-editors.yml`; the table is in the run summary, and a picture of every start is in the artifact.
- The editors take turns. A first round fills the caches and isn't counted.
- **Window appears** is the first time anything of the editor is on the screen. **File is ready** is the last big change of the picture: the file is there and settled. Both count from starting the program and are read from the screen's pixels.
- **Memory** is the private working set of all the editor's processes, as Task Manager counts it. **Reserved** (private bytes) also counts what Windows has moved out of memory. Both leave out the code of the program and of the system, for every editor alike. 1 MB is 1,048,576 bytes.
- **Idle** is the processor time of all its processes over 10 s, starting 20 s after the start.
- All of them had the same window size (1000 × 700), a fresh profile, no network and no tools on `PATH`. Updates, telemetry and VS Code's AI features were off.

### What to keep in mind

- VS Code normally draws with a graphics card. Here the processor did that too, which costs it time and memory.
- VS Code does more than the others out of the box.
- Notepad++ opened only the file, the others its folder too.
- It's one file on one kind of machine. Typing, scrolling and large projects weren't compared.

## Linux, with Zed and RSCode

A first try on 2 January 2027, 5 starts each: LightLine 0.23.0, Zed 1.33.0, RSCode 1.151.0.6, VS Code 1.151.1.

**Don't quote this one as a fair comparison.** Zed and RSCode are made to draw with a graphics card, and this machine has none: the processor did it, which makes them slower and heavier than on a normal PC.

| Median (min–max) | Window appears, s | File is ready, s | Memory, MB | Idle, % of a core | Processes |
| --- | --- | --- | --- | --- | --- |
| LightLine | 0.04 (0.04–0.05) | 0.11 (0.10–0.12) | 33 (32–33) | 0.00 | 2 |
| Zed | 0.26 (0.25–0.28) | 0.46 (0.46–0.49) | 313 (313–315) | 1.00 (0.80–1.10) | 2 |
| RSCode | 0.46 (0.44–0.48) | 0.46 (0.44–0.48) | 440 (439–441) | 2.40 (2.20–2.50) | 2 |
| VS Code | 0.29 (0.28–0.33) | 2.32 (2.24–2.69) | 1,201 (1,184–1,215) | 1.50 (1.10–1.60) | 11 |

| Download, millions of bytes | LightLine | Zed | RSCode | VS Code |
| --- | --- | --- | --- | --- |
| Linux, x64 | 11 | 99 | 166 | 263 |

- [`tools/compare_editors_linux.py`](../tools/compare_editors_linux.py) on a virtual machine with 4 cores (Intel Xeon, 2.1 GHz), 15 GB of memory and Ubuntu 24.04, on a virtual screen (Xvfb, 1280 × 800), without a network. The same file, and the same meaning of "window" and "ready" as on Windows.
- Memory is counted in another way than on Windows (PSS: shared memory is divided between the programs that use it, and the program's own code counts), so don't compare the two tables.
- The windows had each editor's own size. LightLine's was smaller than Zed's and VS Code's.

A fair test of Zed and RSCode needs a Windows PC with a graphics card. That hasn't been done.

## An earlier test with RSCode

15 December 2026, on the maintainer's Windows PC: LightLine 0.17.0 and RSCode 1.150.0.1 opening the source code of VS Code 1.150.0, median of 5. It used another script, so its numbers don't compare with the ones above.

| | LightLine | RSCode |
| --- | --- | --- |
| Window appears | 0.05 s | 0.39 s |
| Ready | 0.30 s | 3.95 s |
| Most private memory used | 99 MiB | 491 MiB |
| Idle, % of a core | 0.10 | 0.78 |
