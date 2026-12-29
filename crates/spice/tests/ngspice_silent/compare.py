#!/usr/bin/env python3
"""What a netlist leaves out, and what a run could drop without a word: Voltage beside ngspice.

usage: compare.py SIM        SIM is the example `sim` of quarter-spice, built with --release. ngspice must be installed.

Prints one line for each case and value: Voltage, ngspice, the difference. The numbers in ../silent.rs come from here.
      python3 crates/spice/tests/ngspice_silent/compare.py $CARGO_TARGET_DIR/release/examples/sim'
"""
import bisect
import os
import subprocess
import sys
import tempfile

NPN = ".model QS NPN(IS=1e-15 BF=100 CJE=8p CJC=4p CJS=50p VJS=0.7 MJS=0.4)"
CMOS = ".model NC NMOS(LEVEL=1 VTO=0.7 KP=110U GAMMA=0.4 LAMBDA=0.04 PHI=0.7 TOX=10N CGSO=0.3N CGDO=0.3N CJ=0.5M CJSW=0.3N)"
# name: (netlist, vectors, where: times for a run in time, None for a point of rest)
CASES = {
    "EXP(0 1)": ("V1 a 0 EXP(0 1)\nR1 a 0 1k\n.tran 10u 200u 0 0.1u", ["V(a)"], [5e-6, 10e-6, 20e-6, 50e-6, 150e-6]),
    "EXP(0 1 5u)": ("V1 a 0 EXP(0 1 5u)\nR1 a 0 1k\n.tran 10u 200u 0 0.1u", ["V(a)"], [5e-6, 10e-6, 20e-6, 50e-6]),
    "EXP(0 1 5u 20u)": ("V1 a 0 EXP(0 1 5u 20u)\nR1 a 0 1k\n.tran 10u 200u 0 0.1u", ["V(a)"], [10e-6, 20e-6, 50e-6]),
    "EXP(0 1 5u 20u 40u)": ("V1 a 0 EXP(0 1 5u 20u 40u)\nR1 a 0 1k\n.tran 10u 200u 0 0.1u", ["V(a)"], [10e-6, 30e-6, 50e-6, 80e-6]),
    "EXP, all six": ("V1 a 0 EXP(0 1 5u 20u 40u 30u)\nR1 a 0 1k\n.tran 10u 200u 0 0.1u", ["V(a)"], [10e-6, 30e-6, 50e-6, 80e-6]),
    "EXP(0 1 0 0 0 0)": ("V1 a 0 EXP(0 1 0 0 0 0)\nR1 a 0 1k\n.tran 10u 200u 0 0.1u", ["V(a)"], [5e-6, 20e-6, 50e-6]),
    "SIN(0 1)": ("V1 a 0 SIN(0 1)\nR1 a 0 1k\n.tran 10u 4m 0 1u", ["V(a)"], [0.3e-3, 1e-3, 3e-3]),
    "SIN(0 1 0)": ("V1 a 0 SIN(0 1 0)\nR1 a 0 1k\n.tran 10u 4m 0 1u", ["V(a)"], [0.3e-3, 1e-3, 3e-3]),
    "SIN(0.5 1 1k 0.2m 100 30)": ("V1 a 0 SIN(0.5 1 1k 0.2m 100 30)\nR1 a 0 1k\n.tran 10u 4m 0 1u", ["V(a)"], [0.1e-3, 0.3e-3, 1e-3, 3e-3]),
    "SFFM(0 1)": ("V1 a 0 SFFM(0 1)\nR1 a 0 1k\n.tran 10u 4m 0 1u", ["V(a)"], [0.3e-3, 1e-3, 3e-3]),
    "SFFM(0 1 2k)": ("V1 a 0 SFFM(0 1 2k)\nR1 a 0 1k\n.tran 5u 4m 0 1u", ["V(a)"], [0.3e-3, 1.1e-3, 3.1e-3]),
    "SFFM(0 1 2k 3)": ("V1 a 0 SFFM(0 1 2k 3)\nR1 a 0 1k\n.tran 5u 4m 0 1u", ["V(a)"], [0.3e-3, 1.1e-3, 3.1e-3]),
    "SFFM(0 1 20k 2 1k)": ("V1 a 0 SFFM(0 1 20k 2 1k)\nR1 a 0 1k\n.tran 5u 4m 0 0.1u", ["V(a)"], [0.31e-3, 1.12e-3, 3.13e-3]),
    "tnom, diode": ("V1 a 0 5\nR1 a d 1k\nD1 d 0 DX\n.model DX D(IS=1e-14 RS=1)\n.options tnom=50\n.op", ["V(d)"], None),
    "tnom, diode with its own": ("V1 a 0 5\nR1 a d 1k\nD1 d 0 DX\n.model DX D(IS=1e-14 RS=1 TNOM=27)\n.options tnom=50\n.op", ["V(d)"], None),
    "tnom, resistor": ("V1 i 0 3\nR1 i o 10k tc1=0.01\nR2 o 0 10k\n.options tnom=50\n.temp 77\n.op", ["V(o)"], None),
    "tnom, bipolar": ("V1 c 0 5\nR1 c b 470k\nR2 c k 2k\nQ1 k b 0 QX\n.model QX NPN(IS=1e-14 BF=100 XTB=1.5 VAF=80)\n.options tnom=50\n.op", ["V(b)", "V(k)"], None),
    "tnom, mosfet": ("V1 d 0 5\nV2 g 0 2\nR1 d k 5k\nM1 k g 0 0 NC W=5u L=1u\n" + CMOS + "\n.options tnom=50\n.op", ["V(k)"], None),
    "bipolar with CJS": ("V1 c 0 5\nVb i 0 PULSE(0 5 10n 5n 5n 100n 1u)\nR1 i b 10k\nR2 c k 1k\nVe e 0 0\nVs s 0 0\nQ1 k b e s QS\n" + NPN + "\n.tran 0.1n 60n", ["I(Ve)", "I(Vs)", "Ie(Q1)", "Ic(Q1)", "Ib(Q1)"], [13e-9, 30e-9, 45e-9]),
    "mosfet, its ends in time": ("V1 c 0 3.3\nVg i 0 PULSE(0 3.3 1n 0.2n 0.2n 5n 20n)\nVh i g 0\nR1 c k 10k\nVd k d 0\nVe e 0 0\nVb b 0 0\nM1 d g e b NC W=20u L=1u AD=20p AS=20p PD=40u PS=40u\n" + CMOS + "\n.tran 5p 4n", ["I(Vd)", "Id(M1)", "I(Vh)", "Ig(M1)", "I(Ve)", "Is(M1)"], [1.05e-9, 1.1e-9, 1.15e-9, 2e-9]),
    "param x = 1 + 2": (".param x = 1 + 2\nV1 a 0 {x}\nR1 a 0 1k\n.op", ["V(a)"], None),
    "param x = 1 -2": (".param x = 1 -2\nV1 a 0 {x}\nR1 a 0 1k\n.op", ["V(a)"], None),
    "param x = 1 + 2 y = 3 * x": (".param x = 1 + 2 y = 3 * x\nV1 a 0 {y}\nR1 a 0 1k\n.op", ["V(a)"], None),
    "param x = 2 * (3 + 1)": (".param x = 2 * (3 + 1)\nV1 a 0 {x}\nR1 a 0 1k\n.op", ["V(a)"], None),
    "temp 25": ("V1 i 0 3\nR1 i o 10k tc1=0.01\nD1 o 0 DX\n.model DX D(IS=1e-14)\n.temp 25\n.op", ["V(o)"], None),
    "temp 85": ("V1 i 0 3\nR1 i o 10k tc1=0.01\nD1 o 0 DX\n.model DX D(IS=1e-14)\n.temp 85\n.op", ["V(o)"], None),
    "options temp=25, then temp 85": ("V1 i 0 3\nR1 i o 10k tc1=0.01 tc2=0.0001\nR2 o 0 10k\n.options temp=25\n.temp 85\n.op", ["V(o)"], None),
    "temp 85, then options temp=25": ("V1 i 0 3\nR1 i o 10k tc1=0.01 tc2=0.0001\nR2 o 0 10k\n.temp 85\n.options temp=25\n.op", ["V(o)"], None),
    "PULSE(0 1)": ("V1 a 0 PULSE(0 1)\nR1 a 0 1k\n.tran 1u 20u 0 0.01u", ["V(a)"], [0.25e-6, 0.5e-6, 5e-6]),
    "PULSE(0 1 0 0 0 5u 20u)": ("V1 a 0 PULSE(0 1 0 0 0 5u 20u)\nR1 a 0 1k\n.tran 1u 20u 0 0.01u", ["V(a)"], [0.5e-6, 3e-6, 5.5e-6]),
    ".tran, then EXP zeros": (".tran 10u 200u 0 0.1u\nV1 a 0 EXP(0 1 0 0 0 0)\nR1 a 0 1k", ["V(a)"], [13.12e-6, 21.12e-6]),
    "temp 25 85": ("V1 i 0 3\nR1 i o 10k tc1=0.01\nR2 o 0 10k\n.temp 25 85\n.op", ["V(o)"], None),
    "temp in a value": ("V1 a 0 3\nR1 a o {1k*(1+0.01*(temper-27))}\nR2 o 0 1k\n.temp 127\n.op", ["V(o)"], None),
}


def ours(sim, path):
    r = subprocess.run([sim, path], capture_output=True, text=True, timeout=600)
    if r.returncode:
        return r.stderr.strip()
    rows = [l.split(",") for l in r.stdout.splitlines() if l and not l.startswith("#")]
    head = rows[0]
    return {h.lower(): ([float(r[0]) for r in rows[1:]], [float(r[i]) for r in rows[1:]]) for i, h in enumerate(head)}


def theirs(text, vectors, work):
    names = [v for v in vectors if v[:2].lower() in ("v(", "i(")]
    data = os.path.join(work, "out.txt")
    if os.path.exists(data):
        os.remove(data)
    deck = os.path.join(work, "ng.cir")
    open(deck, "w").write(f"t\n{text}\n.control\nrun\nwrdata {data} {' '.join(names)}\n.endc\n.end\n")
    r = subprocess.run(["ngspice", "-b", deck], capture_output=True, text=True, cwd=work, timeout=600)
    if not os.path.exists(data):
        return (r.stdout + r.stderr).strip()[-600:]
    rows = [[float(x) for x in l.split()] for l in open(data) if l.strip()]
    return {n.lower(): ([r[2 * i] for r in rows], [r[2 * i + 1] for r in rows]) for i, n in enumerate(names)}


def at(curve, where):
    x, y = curve
    if where is None:
        return y[0]
    i = min(max(bisect.bisect_left(x, where), 1), len(x) - 1)
    a, b = x[i - 1], x[i]
    return y[i] if a == b else y[i - 1] + (y[i] - y[i - 1]) * (where - a) / (b - a)


def main():
    sim = os.path.abspath(sys.argv[1])
    print(subprocess.run(["ngspice", "--version"], capture_output=True, text=True).stdout.splitlines()[1])
    with tempfile.TemporaryDirectory() as work:
        for name, (text, vectors, where) in CASES.items():
            path = os.path.join(work, "c.cir")
            open(path, "w").write(f"t\n{text}\n.end\n")
            a, b = ours(sim, path), theirs(text, vectors, work)
            for v in vectors:
                for w in where or [None]:
                    x = at(a[v.lower()], w) if isinstance(a, dict) else None
                    y = at(b[v.lower()], w) if isinstance(b, dict) and v.lower() in b else None
                    off = "" if x is None or y is None else f"{x - y:+.3e}"
                    print(f"{name:28} {v:8} {'rest' if w is None else format(w, '.3g'):8} voltage {'-' if x is None else format(x, '.7g'):14} ngspice {'-' if y is None else format(y, '.7g'):14} {off}")
            for who, r in (("voltage", a), ("ngspice", b)):
                if not isinstance(r, dict):
                    print(f"{name:28} {who} said: {r}")


main()
