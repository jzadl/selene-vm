#!/usr/bin/env python3
"""Generate a DTB provenance report and a TOML profile patch from real DTS.

Every value cites the DTS node and property (and line number) from which it
came. Provenance is FIRMWARE:<generation>; anything not present is TODO(verify).
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

KEEP_PREFIXES = ("/chosen", "/cpus", "/memory", "/reserved-memory", "/firmware", "/psci", "/aliases")


def parse_nodes(text: str) -> list[dict]:
    stack: list[str] = []
    nodes: list[dict] = []
    buffer = ""
    for lineno, raw in enumerate(text.splitlines(), 1):
        code = raw.split("//", 1)[0] if not raw.strip().startswith("//") else ""
        for ch in code:
            if ch == "{":
                before = buffer.strip()
                if before in ("", "/"):
                    if not stack:
                        stack.append("/")
                else:
                    name = before.rsplit(":", 1)[-1].strip()
                    parent = stack[-1] if stack else "/"
                    full = f"/{name.lstrip('/')}" if parent == "/" else f"{parent}/{name}"
                    stack.append(full)
                    nodes.append({"path": full, "line": lineno, "props": []})
                buffer = ""
            elif ch == "}":
                flush(buffer, stack, nodes)
                if stack:
                    stack.pop()
                buffer = ""
            elif ch == ";":
                flush(buffer, stack, nodes)
                buffer = ""
            else:
                buffer += ch
        buffer += " "
    return nodes


def flush(buffer: str, stack: list[str], nodes: list[dict]) -> None:
    t = buffer.strip()
    if not t or t.startswith("/dts-v1/") or t.startswith("#include") or "=" not in t:
        return
    k, v = t.split("=", 1)
    if not stack:
        return
    current = stack[-1]
    for n in reversed(nodes):
        if n["path"] == current:
            n["props"].append((k.strip(), v.strip().rstrip(";").strip(), n["line"]))
            return


def prop(node: dict, key: str):
    for k, v, line in node.get("props", []):
        if k == key:
            return v, line
    return None


def values(v: str) -> list[str]:
    return re.findall(r"0x[0-9a-fA-F]+|[0-9]+", v)


def hexint(token: str) -> int | None:
    try:
        return int(token, 16) if token.lower().startswith("0x") else int(token, 10)
    except ValueError:
        return None


def reg_base_size(v: str) -> tuple[str, str]:
    t = values(v)
    nums = [hexint(x) for x in t]
    if len(nums) == 4 and all(x is not None for x in nums):
        a, b, c, d = nums  # type: ignore
        return f"0x{(a << 32) | b:x}", f"0x{(c << 32) | d:x}"
    if len(nums) == 2 and all(x is not None for x in nums):
        return f"0x{nums[0]:x}", f"0x{nums[1]:x}"  # type: ignore
    return "TODO(verify)", "TODO(verify)"


def find(nodes: list[dict], predicate) -> list[dict]:
    return [n for n in nodes if predicate(n)]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--dts", required=True, type=Path)
    ap.add_argument("--generation", required=True)
    ap.add_argument("--firmware", required=True)
    ap.add_argument("--out-doc", required=True, type=Path)
    ap.add_argument("--out-toml", required=True, type=Path)
    ap.add_argument("--out-json", required=True, type=Path)
    args = ap.parse_args()
    text = args.dts.read_text()
    nodes = parse_nodes(text)
    source = f"FIRMWARE:{args.generation} ({args.firmware}:{args.dts.name})"
    decompile_report = args.dts.parent / f"{args.generation}-dtb-decompile.json"
    try:
        decompile = json.loads(decompile_report.read_text())
    except Exception:
        decompile = {"decompiler": "TODO(verify)", "fidelity": "TODO(verify)", "dtb_count": "TODO(verify)"}

    def cite(node: dict, key: str, value: str) -> str:
        p = prop(node, key)
        line = p[1] if p else node["line"]
        return f"{source}:{node['path']}:{key}:line {line} = {value}"

    memory_nodes = find(nodes, lambda n: n["path"].startswith("/memory"))
    reserved_nodes = find(nodes, lambda n: n["path"].startswith("/reserved-memory"))
    chosen = find(nodes, lambda n: n["path"] == "/chosen")
    cpu_nodes = find(nodes, lambda n: "/cpu@" in n["path"])
    gic_nodes = find(nodes, lambda n: "interrupt-controller" in n["path"].lower() or "gic" in n["path"].lower())
    timer_nodes = find(nodes, lambda n: "timer" in n["path"].lower() or "timer" in (prop(n, "compatible") or ("", 0))[0].lower())
    uart_nodes = find(nodes, lambda n: "uart" in n["path"].lower() or "serial" in n["path"].lower() or "uart" in (prop(n, "compatible") or ("", 0))[0].lower())
    msdc_nodes = find(nodes, lambda n: "msdc" in n["path"].lower() or "mmc" in n["path"].lower() or "msdc" in (prop(n, "compatible") or ("", 0))[0].lower())
    pmic_nodes = find(nodes, lambda n: "pmic" in n["path"].lower() or "pwrap" in n["path"].lower() or "regulator" in n["path"].lower())

    regions = []
    for n in memory_nodes + reserved_nodes:
        p = prop(n, "reg")
        if not p:
            continue
        base, size = reg_base_size(p[0])
        regions.append({
            "name": n["path"],
            "node": n["path"],
            "base": base,
            "size": size,
            "provenance": cite(n, "reg", p[0]),
            "fidelity": "EXACT",
            "note": "memory/reserved-memory region from the real boot.img DTB",
        })

    interrupts = []
    for n in nodes:
        p = prop(n, "interrupts")
        if p:
            interrupts.append(cite(n, "interrupts", p[0]))
        p = prop(n, "interrupt-parent")
        if p and n["path"] in ("/", "/soc"):
            interrupts.append(cite(n, "interrupt-parent", p[0]))

    bootargs = None
    if chosen:
        p = prop(chosen[0], "bootargs")
        if p:
            bootargs = p[0].strip('"')

    facts = {
        "generation": args.generation,
        "source": source,
        "decompile_report": str(decompile_report),
        "decompiler": decompile.get("decompiler", "TODO(verify)"),
        "decompile_fidelity": decompile.get("fidelity", "TODO(verify)"),
        "dtb_count": decompile.get("dtb_count", "TODO(verify)"),
        "firmware": args.firmware,
        "dts": str(args.dts),
        "node_count": len(nodes),
        "memory_regions": regions,
        "interrupts": interrupts[:80],
        "chosen_bootargs": bootargs,
        "cpu_count": len(cpu_nodes),
        "cpu_compatible": sorted({(prop(n, "compatible") or ("TODO(verify)", 0))[0].strip('"') for n in cpu_nodes}),
        "gic_nodes": [{"node": n["path"], "compatible": (prop(n, "compatible") or ("TODO(verify)", 0))[0], "reg": (prop(n, "reg") or ("TODO(verify)", 0))[0]} for n in gic_nodes[:8]],
        "timer_nodes": [{"node": n["path"], "compatible": (prop(n, "compatible") or ("TODO(verify)", 0))[0]} for n in timer_nodes[:8]],
        "uart_nodes": [{"node": n["path"], "compatible": (prop(n, "compatible") or ("TODO(verify)", 0))[0], "reg": (prop(n, "reg") or ("TODO(verify)", 0))[0]} for n in uart_nodes[:12]],
        "msdc_nodes": [{"node": n["path"], "compatible": (prop(n, "compatible") or ("TODO(verify)", 0))[0], "reg": (prop(n, "reg") or ("TODO(verify)", 0))[0]} for n in msdc_nodes[:12]],
        "pmic_nodes": [{"node": n["path"], "compatible": (prop(n, "compatible") or ("TODO(verify)", 0))[0]} for n in pmic_nodes[:12]],
        "reserved_memory_nodes": [{"node": n["path"], "reg": (prop(n, "reg") or ("TODO(verify)", 0))[0]} for n in reserved_nodes[:30]],
        "todo_verify": [
            "QEMU GICv3, arch timer, PL011, and virtio-mmio replacements are SPEC/STUB, not hardware facts.",
            "The MT6768 clocks, regulators, PMIC driver semantics, and MSDC timing remain TODO(verify) with a real kernel/driver source.",
        ],
    }
    args.out_json.parent.mkdir(parents=True, exist_ok=True)
    args.out_json.write_text(json.dumps(facts, indent=2, sort_keys=True) + "\n")

    # TOML profile patch. Arrays of tables are last so the serializer remains valid.
    def esc(s: str) -> str:
        return json.dumps(s)

    lines = [
        f"# Generated from {args.dts} by scripts/dtb_report.py. Do not edit by hand.",
        "[memory_map]",
        f"source = {esc(source)}",
        f"provenance = {esc('FIRMWARE:' + args.generation)}",
        "fidelity = \"FAITHFUL\"",
    ]
    for x in facts["interrupts"][:40]:
        lines.append(f"interrupts = {esc(x)}" if False else f"# interrupt: {x}")
    lines.append("interrupts = [" + ", ".join(esc(x) for x in facts["interrupts"][:40]) + "]")
    lines.append("todo_verify = [" + ", ".join(esc(x) for x in facts["todo_verify"]) + "]")
    lines.append("")
    lines.append("[chosen]")
    if bootargs:
        lines.append(f"bootargs = {esc(bootargs)}")
    lines.append(f"bootargs_provenance = {esc(source + ':/chosen:bootargs')}")
    lines.append("")
    for r in regions:
        lines.append("[[memory_map.regions]]")
        for k in ("name", "node", "base", "size", "provenance", "fidelity", "note"):
            lines.append(f"{k} = {esc(r[k])}")
        lines.append("")
    args.out_toml.parent.mkdir(parents=True, exist_ok=True)
    args.out_toml.write_text("\n".join(lines) + "\n")

    doc = [
        f"# Firmware {args.generation.upper()} DTB report",
        "",
        f"- **Provenance:** `{source}`",
        f"- **Fidelity:** `FAITHFUL` for values read from the real DTB; `STUB`/`SPEC` for QEMU replacements.",
        f"- **DTB decompiler:** `{facts['decompiler']}` (`{facts['decompile_fidelity']}`); see `reports/{args.generation}-dtb-decompile.json`. A Python `fdt` result would be labelled STUB and never claimed as `dtc` success.",
        f"- **DTS:** `reports/{args.generation}-dtb.dts`.",
        f"- **Nodes parsed:** {len(nodes)}",
        f"- **CPU nodes:** {len(cpu_nodes)}; compatible values: {', '.join(facts['cpu_compatible']) or 'TODO(verify)'}",
        f"- **chosen/bootargs:** `{bootargs or 'TODO(verify)'}`",
        "",
        "## Memory and reserved-memory regions",
        "",
        "| Node | reg | Base | Size | Provenance |",
        "| --- | --- | --- | --- | --- |",
    ]
    for r in regions:
        doc.append(f"| `{r['node']}` | from DTB | `{r['base']}` | `{r['size']}` | `{r['provenance']}` |")
    doc += [
        "",
        "## Interrupt map (first entries)",
        "",
    ]
    for x in facts["interrupts"][:20] or ["TODO(verify): no interrupt properties found"]:
        doc.append(f"- `{x}`")
    doc += ["", "## UART nodes", ""]
    for x in facts["uart_nodes"] or [{"node": "TODO(verify)", "compatible": "TODO(verify)", "reg": "TODO(verify)"}]:
        doc.append(f"- `{x['node']}`: compatible `{x['compatible']}`, reg `{x['reg']}`")
    doc += ["", "## MSDC / storage nodes", ""]
    for x in facts["msdc_nodes"] or [{"node": "TODO(verify)", "compatible": "TODO(verify)", "reg": "TODO(verify)"}]:
        doc.append(f"- `{x['node']}`: compatible `{x['compatible']}`, reg `{x['reg']}`")
    doc += ["", "## PMIC / regulator nodes", ""]
    for x in facts["pmic_nodes"] or [{"node": "TODO(verify)", "compatible": "TODO(verify)"}]:
        doc.append(f"- `{x['node']}`: compatible `{x['compatible']}`")
    doc += ["", "## GIC / timer nodes", ""]
    for x in facts["gic_nodes"] + facts["timer_nodes"]:
        doc.append(f"- `{x['node']}`: compatible `{x.get('compatible','TODO(verify)')}`")
    doc += ["", "## Reserved-memory nodes", ""]
    for x in facts["reserved_memory_nodes"] or [{"node": "TODO(verify)", "reg": "TODO(verify)"}]:
        doc.append(f"- `{x['node']}`: reg `{x['reg']}`")
    doc += ["", "## TODO(verify)", ""] + [f"- {x}" for x in facts["todo_verify"]]
    args.out_doc.parent.mkdir(parents=True, exist_ok=True)
    args.out_doc.write_text("\n".join(doc) + "\n")
    print(json.dumps({"nodes": len(nodes), "regions": len(regions), "interrupts": len(facts["interrupts"]), "out_doc": str(args.out_doc)}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
