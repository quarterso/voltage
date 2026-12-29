# Glasgow Interface Explorer, revC3

A real KiCad project, kept so that Voltage's KiCad readers are tried on files nobody wrote for them.

- Project: Glasgow Interface Explorer, base board, revision C3 (the board file says C3; the root sheet's title block still
  says C2).
- Source: https://github.com/GlasgowEmbedded/glasgow, commit `76e5126d7bb6`.
- Licence: 0BSD. "Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is
  hereby granted." The licence file is in the upstream repository.
- Copied: 20 December 2026. The files are unchanged: `glasgow.kicad_pcb`, `glasgow.kicad_sch`, `io_banks.kicad_sch`,
  `io_buffer.kicad_sch`, `glasgow.kicad_pro`.
- `kicad-cli-10.0.8.net` is not from upstream. It is what KiCad 10.0.8 wrote for `glasgow.kicad_sch` with
  `kicad-cli sch export netlist` on 20 December 2026 (a Mac with KiCad installed). Only its `(source ...)` lines were
  changed, to the file name, so that no path of the machine stays in it.
- `count.py` counts the facts the tests hold Voltage to. Run it with `python3 -I count.py .` in this folder. It shares no
  code with Voltage. The tests that use these files are `apps/voltage/tests/real_kicad_glasgow.rs`. What was counted, what
  Voltage said, and what is not proven stands in `../RESULT.md`.

## count.py

```python
#!/usr/bin/env python3
"""Counts facts of a KiCad project with a small s-expression reader. Standard library only.
Usage: python3 count.py DIR   (DIR holds glasgow.kicad_pcb and the .kicad_sch files)
It shares no code with Voltage."""
import json, re, sys, os

def tokens(text):
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c in " \t\r\n":
            i += 1
        elif c in "()":
            yield c
            i += 1
        elif c == '"':
            j, s = i + 1, []
            while text[j] != '"':
                if text[j] == "\\":
                    j += 1
                s.append(text[j])
                j += 1
            yield ("s", "".join(s))
            i = j + 1
        else:
            j = i
            while j < n and text[j] not in " \t\r\n()":
                j += 1
            yield ("a", text[i:j])
            i = j

def parse(text):
    stack, cur = [], []
    for t in tokens(text):
        if t == "(":
            stack.append(cur)
            cur = []
        elif t == ")":
            done, cur = cur, stack.pop()
            cur.append(done)
        else:
            cur.append(t[1])
    return cur[0]

def kids(node, name):
    return [k for k in node if isinstance(k, list) and k and k[0] == name]

def prop(node, name):
    for p in kids(node, "property"):
        if len(p) > 2 and p[1] == name:
            return p[2]
    return ""

def board(path):
    root = parse(open(path, encoding="utf-8").read())
    fps = kids(root, "footprint")
    # Version 7 and older write the reference as (fp_text reference "R1" ...), version 8 as a property.
    def ref(f):
        r = prop(f, "Reference")
        if r:
            return r
        return next((t[2] for t in kids(f, "fp_text") if len(t) > 2 and t[1] == "reference"), "")
    refs = [ref(f) for f in fps]
    # A footprint with no reference, a # reference or a * in it is no part to Voltage.
    parts = [r for r in refs if r and not r.startswith("#") and "*" not in r]
    declared = [n[2] for n in kids(root, "net") if len(n) > 2 and n[2] != ""]
    named = {n.lstrip("/") for n in declared if not n.startswith("Net-(") and not n.startswith("unconnected-(")}
    used = {p_net[2] for f in fps for pad in kids(f, "pad") for p_net in kids(pad, "net") if len(p_net) > 2 and p_net[2]}
    board.refs = set(parts)
    named_pads = 0
    for f, r in zip(fps, refs):
        if r and not r.startswith("#") and "*" not in r:
            for pad in kids(f, "pad"):
                for pn in kids(pad, "net"):
                    if len(pn) > 2 and pn[2] and not pn[2].startswith("Net-(") and not pn[2].startswith("unconnected-("):
                        named_pads += 1
    return {"footprints": len(fps), "distinct_references": len(set(refs)), "parts_with_real_reference": len(parts),
            "pads_on_named_nets": named_pads, "declared_nets": len(declared), "named_nets_without_Net_or_unconnected": len(named), "nets_used_by_a_pad": len(used),
            "title": (kids(root, "title_block") or [[]])[0][1:3]}

def sheet(path):
    root = parse(open(path, encoding="utf-8").read())
    syms = [s for s in kids(root, "symbol") if kids(s, "lib_id")]  # placed symbols; lib_symbols holds the library ones
    refs = [prop(s, "Reference") for s in syms]
    real = {r for r in refs if r and not r.startswith("#")}
    labels = {l[1] for k in ("label", "global_label", "hierarchical_label") for l in kids(root, k)}
    boxes = [(prop(s, "Sheetname"), prop(s, "Sheetfile")) for s in kids(root, "sheet")]
    inst = {}
    for sy in syms:
        for i in kids(sy, "instances"):
            for pr in kids(i, "project"):
                for pa in kids(pr, "path"):
                    for r in kids(pa, "reference"):
                        inst.setdefault(pa[1], set()).add(r[1])
    sheet.refs = getattr(sheet, "refs", set()) | {r for v in inst.values() for r in v if not r.startswith("#")}
    return {"placed_symbols": len(syms), "distinct_real_references": len(real), "power_or_aid_symbols": len(refs) - len([r for r in refs if r and not r.startswith("#")]),
            "distinct_label_names": len(labels), "sheet_boxes": boxes}

if __name__ == "__main__":
    d = sys.argv[1]
    out = {"board": board(os.path.join(d, "glasgow.kicad_pcb")), "sheets": {}}
    for f in sorted(os.listdir(d)):
        if f.endswith(".kicad_sch"):
            out["sheets"][f] = sheet(os.path.join(d, f))
    names = {f: [b[0] for b in v["sheet_boxes"]] for f, v in out["sheets"].items()}
    files = {f: [b[1] for b in v["sheet_boxes"]] for f, v in out["sheets"].items()}
    def walk(f, path):
        yield path
        for n, g in zip(names[f], files[f]):
            yield from walk(g, path + n + "/")
    out["hierarchy"] = list(walk("glasgow.kicad_sch", "/"))
    out["schematic_parts_over_all_instances"] = len(sheet.refs)
    out["board_references_not_in_schematic"] = sorted(board.refs - sheet.refs)
    out["schematic_references_not_on_board"] = sorted(sheet.refs - board.refs)
    print(json.dumps(out, indent=2))
```
