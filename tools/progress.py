#!/usr/bin/env python3
"""Generate AnyPS5-style Raycast Port Progress SVG maps, interactive HTML, and README block."""

from __future__ import annotations

import argparse
import html
import json
import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATA_PATH = ROOT / "docs" / "progress.json"
SVG_DARK_PATH = ROOT / "docs" / "progress-dark.svg"
SVG_LIGHT_PATH = ROOT / "docs" / "progress-light.svg"
HTML_PATH = ROOT / "docs" / "progress.html"
README_PATH = ROOT / "README.md"

MARKER_START = "<!-- PROGRESS_SUMMARY:START -->"
MARKER_END = "<!-- PROGRESS_SUMMARY:END -->"
VALID_STATUSES = ("done", "in_progress", "planned")

PALETTES = {
    "dark": {
        "bg": "#0d1117",
        "panel_bg": "#11161d",
        "panel_border": "#000000",
        "box_bg": "#1b2129",
        "header_bg": "#2b313a",
        "header_text": "#f0f6fc",
        "title_text": "#f0f6fc",
        "muted_text": "#8b949e",
        "border": "#090c10",
        "cell_gap": "#11161d",
        "done": "#2ea043",
        "in_progress": "#d29922",
        "planned": "#505760",
    },
    "light": {
        "bg": "#ffffff",
        "panel_bg": "#f6f8fa",
        "panel_border": "#d0d7de",
        "box_bg": "#eaeef2",
        "header_bg": "#dfe5ec",
        "header_text": "#1f2328",
        "title_text": "#1f2328",
        "muted_text": "#57606a",
        "border": "#ffffff",
        "cell_gap": "#ffffff",
        "done": "#1a7f37",
        "in_progress": "#bf8700",
        "planned": "#cfd7df",
    },
}


def load_data() -> dict:
    data = json.loads(DATA_PATH.read_text(encoding="utf-8"))
    seen_ids = set()
    tier_ids = {t["id"] for t in data["tiers"]}
    for mod in data["modules"]:
        mid = mod["id"]
        if mid in seen_ids:
            raise ValueError(f"duplicate module id: {mid}")
        seen_ids.add(mid)
        if mod["tier"] not in tier_ids:
            raise ValueError(f"unknown tier {mod['tier']!r} on {mid}")
        if not mod["items"]:
            raise ValueError(f"module {mid} has no items")
        for item in mod["items"]:
            if item["status"] not in VALID_STATUSES:
                raise ValueError(f"invalid status {item['status']!r} on {mid}/{item['name']}")
            rel = item.get("path")
            if rel and not (ROOT / rel).exists():
                raise ValueError(f"missing path {rel!r} on {mid}/{item['name']}")
    return data


def count_items(modules: list[dict]) -> tuple[int, int, int, int]:
    done = wip = planned = 0
    for mod in modules:
        for item in mod["items"]:
            st = item["status"]
            if st == "done":
                done += 1
            elif st == "in_progress":
                wip += 1
            else:
                planned += 1
    return done, wip, planned, done + wip + planned


def pct(num: float, den: int, decimals: int = 1) -> str:
    if den <= 0:
        return "0%"
    val = (num / den) * 100.0
    text = f"{val:.{decimals}f}"
    return f"{text.rstrip('0').rstrip('.')}%"


def parity_pct(done: int, wip: int, total: int) -> int:
    if total <= 0:
        return 0
    return round(((done + wip * 0.5) / total) * 100.0)


def worst_ratio(row: list[tuple[float, dict]], side: float) -> float:
    if not row or side <= 0:
        return float("inf")
    s = sum(a for a, _ in row)
    hi = max(a for a, _ in row)
    lo = min(a for a, _ in row)
    if s <= 0 or lo <= 0:
        return float("inf")
    s2 = s * s
    side2 = side * side
    return max((side2 * hi) / s2, s2 / (side2 * lo))


def squarify_layout(
    items: list[tuple[float, dict]],
    x: float,
    y: float,
    w: float,
    h: float,
) -> list[tuple[float, float, float, float, dict]]:
    total = sum(v for v, _ in items)
    if total <= 0 or w <= 0 or h <= 0:
        return []
    scale = (w * h) / total
    scaled = sorted(((v * scale, m) for v, m in items), key=lambda pair: -pair[0])
    out: list[tuple[float, float, float, float, dict]] = []

    def layout_row(row: list[tuple[float, dict]], rx: float, ry: float, rw: float, rh: float):
        row_area = sum(a for a, _ in row)
        if rw >= rh:
            band_w = row_area / rh if rh > 0 else 0
            cy = ry
            for area, mod in row:
                bh = area / band_w if band_w > 0 else 0
                out.append((rx, cy, band_w, bh, mod))
                cy += bh
            return rx + band_w, ry, rw - band_w, rh
        band_h = row_area / rw if rw > 0 else 0
        cx = rx
        for area, mod in row:
            bw = area / band_h if band_h > 0 else 0
            out.append((cx, ry, bw, band_h, mod))
            cx += bw
        return rx, ry + band_h, rw, rh - band_h

    rem = list(scaled)
    row: list[tuple[float, dict]] = []
    rx, ry, rw, rh = x, y, w, h
    while rem:
        side = min(rw, rh)
        candidate = rem[0]
        if not row or worst_ratio(row + [candidate], side) <= worst_ratio(row, side):
            row.append(candidate)
            rem.pop(0)
        else:
            rx, ry, rw, rh = layout_row(row, rx, ry, rw, rh)
            row = []
    if row:
        layout_row(row, rx, ry, rw, rh)
    return out


def pack_squares(count: int, w: float, h: float, pad: float = 2.0) -> tuple[int, int, float, float, float]:
    inner_w = max(1.0, w - pad * 2)
    inner_h = max(1.0, h - pad * 2)
    best = (1, count, 1.0, pad, pad)
    for cols in range(1, count + 1):
        rows = math.ceil(count / cols)
        size = min(inner_w / cols, inner_h / rows)
        if size > best[2] or (
            abs(size - best[2]) < 1e-6 and (cols * rows - count) < (best[0] * best[1] - count)
        ):
            grid_w = cols * size
            grid_h = rows * size
            ox = pad + (inner_w - grid_w) * 0.5
            oy = pad + (inner_h - grid_h) * 0.5
            best = (cols, rows, size, ox, oy)
    return best


def truncate_label(label: str, max_px: float, char_w: float = 6.2) -> str:
    max_chars = max(2, int(max_px / char_w))
    if len(label) <= max_chars:
        return label
    return label[: max_chars - 1].rstrip() + "…"


def render_module_svg(
    lines: list[str],
    mod: dict,
    x: float,
    y: float,
    w: float,
    h: float,
    pal: dict[str, str],
    header_h: float = 17.0,
) -> None:
    clip_id = f"clip-{mod['id']}"
    done, wip, planned, total = count_items(mod_list := [mod])
    del mod_list
    status_order = {"done": 0, "in_progress": 1, "planned": 2}
    ordered = sorted(mod["items"], key=lambda it: status_order[it["status"]])

    bx = round(x, 1)
    by = round(y, 1)
    bw = round(w, 1)
    bh = round(h, 1)
    hh = min(header_h, max(12.0, bh * 0.34))

    lines.append(f'<g class="mod-box" data-mod="{html.escape(mod["id"])}">')
    lines.append(
        f'  <title>{html.escape(mod["label"])}: {done}/{total} complete'
        + (f", {wip} in progress" if wip else "")
        + f", {planned} planned</title>"
    )
    lines.append(
        f'  <rect x="{bx}" y="{by}" width="{bw}" height="{bh}" '
        f'fill="{pal["box_bg"]}" stroke="{pal["border"]}" stroke-width="1"/>'
    )
    lines.append(
        f'  <rect x="{bx + 0.5}" y="{by + 0.5}" width="{max(0.0, bw - 1.0):.1f}" height="{hh:.1f}" '
        f'fill="{pal["header_bg"]}"/>'
    )
    lines.append(
        f'  <line x1="{bx}" y1="{by + hh:.1f}" x2="{bx + bw:.1f}" y2="{by + hh:.1f}" '
        f'stroke="{pal["border"]}" stroke-width="1"/>'
    )
    label_txt = truncate_label(mod["label"], max(14.0, bw - 10.0), 6.1)
    font_size = 10.5 if hh >= 16.0 else 9.5
    lines.append(
        f'  <clipPath id="{clip_id}"><rect x="{bx + 3:.1f}" y="{by:.1f}" '
        f'width="{max(0.0, bw - 6.0):.1f}" height="{hh:.1f}"/></clipPath>'
    )
    lines.append(
        f'  <text x="{bx + 4.5:.1f}" y="{by + hh * 0.5 + font_size * 0.35:.1f}" '
        f'clip-path="url(#{clip_id})" font-size="{font_size}" font-weight="600" '
        f'fill="{pal["header_text"]}">{html.escape(label_txt)}</text>'
    )

    body_y = by + hh + 1.0
    body_h = max(1.0, bh - hh - 1.5)
    body_x = bx + 1.0
    body_w = max(1.0, bw - 2.0)

    cols, _rows, cell_size, ox, oy = pack_squares(len(ordered), body_w, body_h, pad=3.0)
    gap = 1.2 if cell_size >= 10.0 else (1.0 if cell_size >= 5.5 else 0.7)
    draw_size = max(1.2, cell_size - gap)

    for idx, item in enumerate(ordered):
        col = idx % cols
        row = idx // cols
        cx = body_x + ox + col * cell_size + gap * 0.5
        cy = body_y + oy + row * cell_size + gap * 0.5
        fill = pal[item["status"]]
        st_label = {"done": "Complete", "in_progress": "In Progress", "planned": "Planned"}[
            item["status"]
        ]
        tip = f"{mod['label']} · {item['name']} — {st_label}"
        lines.append(
            f'  <rect x="{cx:.1f}" y="{cy:.1f}" width="{draw_size:.1f}" height="{draw_size:.1f}" '
            f'fill="{fill}"><title>{html.escape(tip)}</title></rect>'
        )
    lines.append("</g>")


def build_svg(data: dict, theme: str) -> str:
    pal = PALETTES[theme]
    by_tier: dict[str, list[dict]] = {"large": [], "medium": [], "small": []}
    for mod in data["modules"]:
        by_tier[mod["tier"]].append(mod)

    done, wip, planned, total = count_items(data["modules"])
    ld, lw, _lp, lt = count_items(by_tier["large"])
    md, mw, _mp, mt = count_items(by_tier["medium"])
    sd, sw, _sp, st = count_items(by_tier["small"])

    width = 1040
    pad_x = 12
    top_y = 32
    panel_gap = 14
    panel_title_y = top_y + 24
    panel_y = panel_title_y + 9
    panel_h = 330

    large_w = 508
    medium_w = width - pad_x * 2 - panel_gap - large_w

    small_cols = 7
    small_rows = math.ceil(len(by_tier["small"]) / small_cols)
    small_cell_gap = 2
    small_total_w = width - pad_x * 2
    small_box_w = (small_total_w - small_cell_gap * (small_cols - 1)) / small_cols
    small_box_h = 56
    small_title_y = panel_y + panel_h + 26
    small_y = small_title_y + 9
    small_h = small_rows * small_box_h + (small_rows - 1) * small_cell_gap
    height = int(small_y + small_h + 14)

    font_stack = (
        "-apple-system,BlinkMacSystemFont,'Segoe UI','Noto Sans',Helvetica,Arial,sans-serif"
    )
    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" '
        f'aria-label="Atlas Raycast Port Progress: {done} of {total} complete, {wip} in progress">',
        f'  <style>text {{ font-family: {font_stack}; }}</style>',
        f'  <rect width="{width}" height="{height}" fill="{pal["bg"]}"/>',
        f'  <text x="{pad_x}" y="22" font-size="16" font-weight="700" fill="{pal["title_text"]}">'
        f'Raycast features*: {pct(done + wip * 0.5, total)} ({done}/{total} done'
        + (f', {wip} in progress' if wip else '')
        + ')</text>',
    ]

    # Inline crisp legend on top right
    legend = [
        ("planned", f"Planned ({planned})"),
        ("in_progress", f"In Progress ({wip})"),
        ("done", f"Complete ({done})"),
    ]
    lx = width - pad_x
    for key, text in legend:
        tw = len(text) * 6.0 + 18
        lx -= tw
        lines.append(
            f'  <rect x="{lx:.1f}" y="11" width="10" height="10" fill="{pal[key]}" '
            f'stroke="{pal["border"]}" stroke-width="0.6"/>'
        )
        lines.append(
            f'  <text x="{lx + 14:.1f}" y="20" font-size="11" fill="{pal["muted_text"]}">'
            f'{html.escape(text)}</text>'
        )
        lx -= 12

    # Tier titles
    large_x = pad_x
    medium_x = pad_x + large_w + panel_gap
    lines.append(
        f'  <text x="{large_x}" y="{panel_title_y}" font-size="13.5" font-weight="700" '
        f'fill="{pal["title_text"]}">Large subsystems: {pct(ld + lw * 0.5, lt)} ({ld}/{lt})</text>'
    )
    lines.append(
        f'  <text x="{medium_x}" y="{panel_title_y}" font-size="13.5" font-weight="700" '
        f'fill="{pal["title_text"]}">Medium modules: {pct(md + mw * 0.5, mt)} ({md}/{mt})</text>'
    )

    # Outer frames
    for px, pw, ph, py in (
        (large_x, large_w, panel_h, panel_y),
        (medium_x, medium_w, panel_h, panel_y),
        (pad_x, small_total_w, small_h, small_y),
    ):
        lines.append(
            f'  <rect x="{px}" y="{py}" width="{pw}" height="{ph}" '
            f'fill="{pal["panel_bg"]}" stroke="{pal["panel_border"]}" stroke-width="1"/>'
        )

    for rx, ry, rw, rh, mod in squarify_layout(
        [(float(len(m["items"])), m) for m in by_tier["large"]],
        large_x,
        panel_y,
        large_w,
        panel_h,
    ):
        render_module_svg(lines, mod, rx, ry, rw, rh, pal)

    for rx, ry, rw, rh, mod in squarify_layout(
        [(float(len(m["items"])), m) for m in by_tier["medium"]],
        medium_x,
        panel_y,
        medium_w,
        panel_h,
    ):
        render_module_svg(lines, mod, rx, ry, rw, rh, pal)

    lines.append(
        f'  <text x="{pad_x}" y="{small_title_y}" font-size="13.5" font-weight="700" '
        f'fill="{pal["title_text"]}">Small features: {pct(sd + sw * 0.5, st)} ({sd}/{st})</text>'
    )

    for idx, mod in enumerate(by_tier["small"]):
        col = idx % small_cols
        row = idx // small_cols
        sx = pad_x + col * (small_box_w + small_cell_gap)
        sy = small_y + row * (small_box_h + small_cell_gap)
        render_module_svg(lines, mod, sx, sy, small_box_w, small_box_h, pal, header_h=17.0)

    lines.append("</svg>\n")
    return "\n".join(lines)


def build_html(data: dict) -> str:
    payload = json.dumps(data, ensure_ascii=False, separators=(",", ":")).replace("</", "<\\/")
    return f"""<!doctype html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Atlas — Raycast Port Progress</title>
<style>
  :root, [data-theme="dark"] {{
    --bg: #0d1117;
    --surface: #161b22;
    --panel: #11161d;
    --box: #1b2129;
    --header: #2b313a;
    --border: #30363d;
    --line: #090c10;
    --text: #f0f6fc;
    --muted: #8b949e;
    --done: #2ea043;
    --wip: #d29922;
    --planned: #505760;
    --accent: #58a6ff;
  }}
  [data-theme="light"] {{
    --bg: #ffffff;
    --surface: #f6f8fa;
    --panel: #f6f8fa;
    --box: #eaeef2;
    --header: #dfe5ec;
    --border: #d0d7de;
    --line: #ffffff;
    --text: #1f2328;
    --muted: #57606a;
    --done: #1a7f37;
    --wip: #bf8700;
    --planned: #cfd7df;
    --accent: #0969da;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans", Helvetica, Arial, sans-serif;
    background: var(--bg);
    color: var(--text);
    line-height: 1.45;
  }}
  .wrap {{ max-width: 1120px; margin: 0 auto; padding: 24px 18px 48px; }}
  header {{
    display: flex; flex-wrap: wrap; gap: 12px; align-items: baseline;
    justify-content: space-between; margin-bottom: 14px;
  }}
  h1 {{ margin: 0; font-size: 22px; letter-spacing: -0.02em; }}
  .links {{ display: flex; gap: 10px; align-items: center; font-size: 13px; }}
  a {{ color: var(--accent); text-decoration: none; }}
  a:hover {{ text-decoration: underline; }}
  button.ctrl {{
    background: var(--surface); color: var(--text); border: 1px solid var(--border);
    padding: 5px 10px; font-size: 12px; cursor: pointer;
  }}
  button.ctrl.active {{ border-color: var(--accent); color: var(--accent); font-weight: 600; }}
  .summary {{
    background: var(--surface); border: 1px solid var(--border);
    padding: 14px 16px; margin-bottom: 16px;
  }}
  .summary-top {{
    display: flex; flex-wrap: wrap; justify-content: space-between; gap: 10px;
    align-items: baseline; margin-bottom: 10px;
  }}
  .big-pct {{ font-size: 18px; font-weight: 700; }}
  .legend {{ display: flex; flex-wrap: wrap; gap: 14px; font-size: 12px; color: var(--muted); }}
  .swatch {{ display: inline-block; width: 10px; height: 10px; margin-right: 5px; vertical-align: -1px; border: 1px solid var(--line); }}
  .bar {{ display: flex; height: 10px; width: 100%; background: var(--planned); border: 1px solid var(--line); }}
  .bar .seg-done {{ background: var(--done); }}
  .bar .seg-wip {{ background: var(--wip); }}
  .toolbar {{
    display: flex; flex-wrap: wrap; gap: 8px; align-items: center;
    justify-content: space-between; margin: 14px 0;
  }}
  .filters {{ display: flex; flex-wrap: wrap; gap: 6px; }}
  input[type="search"] {{
    background: var(--surface); color: var(--text); border: 1px solid var(--border);
    padding: 5px 10px; font-size: 13px; min-width: 240px;
  }}
  .top-grid {{ display: grid; grid-template-columns: 1.05fr 1fr; gap: 14px; margin-bottom: 18px; }}
  @media (max-width: 820px) {{ .top-grid {{ grid-template-columns: 1fr; }} }}
  .section-title {{ font-size: 14px; font-weight: 700; margin: 0 0 6px; }}
  .treemap {{
    position: relative; width: 100%; aspect-ratio: 508 / 330;
    background: var(--panel); border: 1px solid var(--border); overflow: hidden;
  }}
  .small-grid {{
    display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); gap: 2px;
    background: var(--panel); border: 1px solid var(--border); padding: 1px;
  }}
  @media (max-width: 960px) {{ .small-grid {{ grid-template-columns: repeat(4, minmax(0, 1fr)); }} }}
  @media (max-width: 560px) {{ .small-grid {{ grid-template-columns: repeat(2, minmax(0, 1fr)); }} }}
  .mod {{
    position: absolute; background: var(--box); border: 1px solid var(--line);
    display: flex; flex-direction: column; overflow: hidden; cursor: pointer;
  }}
  .small-grid .mod {{ position: relative; height: 64px; }}
  .mod:hover {{ outline: 1px solid var(--accent); z-index: 2; }}
  .mod.selected {{ outline: 1px solid var(--muted); z-index: 1; }}
  .mod.selected:hover {{ outline: 1px solid var(--accent); z-index: 3; }}
  .mod.dim {{ opacity: 0.25; }}
  .mod-h {{
    background: var(--header); border-bottom: 1px solid var(--line);
    font-size: 10.5px; font-weight: 600; padding: 1px 4px; white-space: nowrap;
    overflow: hidden; text-overflow: ellipsis; flex: 0 0 17px; line-height: 15px;
  }}
  .mod-cells {{
    position: relative; flex: 1; margin: 2px;
  }}
  .cell {{ position: absolute; transition: opacity 0.12s; }}
  .cell.done {{ background: var(--done); }}
  .cell.in_progress {{ background: var(--wip); }}
  .cell.planned {{ background: var(--planned); }}
  .cell.dim {{ opacity: 0.16; }}
  .detail {{
    margin-top: 22px; background: var(--surface); border: 1px solid var(--border);
    padding: 14px 16px;
  }}
  .detail h2 {{ margin: 0 0 4px; font-size: 16px; }}
  .detail p {{ margin: 0 0 12px; font-size: 13px; color: var(--muted); }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  th, td {{ text-align: left; padding: 6px 8px; border-bottom: 1px solid var(--border); }}
  th {{ color: var(--muted); font-weight: 600; font-size: 12px; }}
  code {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 11.5px; color: var(--muted); }}
  .badge {{
    display: inline-block; padding: 1px 6px; font-size: 11px; font-weight: 600;
    color: #fff;
  }}
  .badge.done {{ background: var(--done); }}
  .badge.in_progress {{ background: var(--wip); }}
  .badge.planned {{ background: var(--planned); }}
  .note {{ margin-top: 14px; font-size: 12px; color: var(--muted); }}
  #tooltip {{
    position: fixed; pointer-events: none; z-index: 99; display: none;
    background: var(--surface); color: var(--text); border: 1px solid var(--border);
    padding: 7px 9px; font-size: 12px; max-width: 280px;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
  }}
  #tooltip .tt-mod {{ font-size: 11px; color: var(--muted); }}
  #tooltip .tt-name {{ font-weight: 600; margin: 2px 0; }}
</style>
</head>
<body>
<div class="wrap">
  <header>
    <h1>Atlas — Raycast Port Progress</h1>
    <div class="links">
      <a id="repo-link" href="#">GitHub Repository</a>
      <button class="ctrl" id="theme-toggle" type="button">Light theme</button>
    </div>
  </header>

  <section class="summary">
    <div class="summary-top">
      <div class="big-pct" id="overall-text"></div>
      <div class="legend" id="legend"></div>
    </div>
    <div class="bar"><div class="seg-done" id="bar-done"></div><div class="seg-wip" id="bar-wip"></div></div>
    <div class="note" id="scope-note"></div>
  </section>

  <div class="toolbar">
    <div class="filters" id="status-filters">
      <button class="ctrl active" data-filter="all" type="button">All</button>
      <button class="ctrl" data-filter="done" type="button">Complete</button>
      <button class="ctrl" data-filter="in_progress" type="button">In Progress</button>
      <button class="ctrl" data-filter="planned" type="button">Planned</button>
    </div>
    <input id="search" type="search" placeholder="Filter modules or features…" />
  </div>

  <div class="top-grid">
    <div>
      <div class="section-title" id="title-large"></div>
      <div class="treemap" id="map-large"></div>
    </div>
    <div>
      <div class="section-title" id="title-medium"></div>
      <div class="treemap" id="map-medium"></div>
    </div>
  </div>

  <div>
    <div class="section-title" id="title-small"></div>
    <div class="small-grid" id="map-small"></div>
  </div>

  <section class="detail" id="detail-panel"></section>
</div>
<div id="tooltip"></div>
<script id="progress-data" type="application/json">{payload}</script>
<script>
(() => {{
  const data = JSON.parse(document.getElementById("progress-data").textContent);
  document.getElementById("repo-link").href = data.repo_url;
  document.getElementById("scope-note").textContent = "* " + data.scope_note;

  const statusOrder = {{ done: 0, in_progress: 1, planned: 2 }};
  const statusLabel = {{ done: "Complete", in_progress: "In Progress", planned: "Planned" }};

  let activeFilter = "all";
  let searchQuery = "";
  let selectedModId = data.modules[0].id;

  const root = document.documentElement;
  const themeBtn = document.getElementById("theme-toggle");
  const prefLight = window.matchMedia && window.matchMedia("(prefers-color-scheme: light)").matches;
  root.dataset.theme = prefLight ? "light" : "dark";
  themeBtn.textContent = prefLight ? "Dark theme" : "Light theme";
  themeBtn.addEventListener("click", () => {{
    const next = root.dataset.theme === "dark" ? "light" : "dark";
    root.dataset.theme = next;
    themeBtn.textContent = next === "dark" ? "Light theme" : "Dark theme";
  }});

  function counts(mods) {{
    let done = 0, wip = 0, planned = 0;
    for (const m of mods) for (const it of m.items) {{
      if (it.status === "done") done++;
      else if (it.status === "in_progress") wip++;
      else planned++;
    }}
    return {{ done, wip, planned, total: done + wip + planned }};
  }}

  function pct(num, den) {{
    if (!den) return "0%";
    return ((num / den) * 100).toFixed(1).replace(/\\.0$/, "") + "%";
  }}

  function worst(row, side) {{
    if (!row.length || side <= 0) return Infinity;
    const s = row.reduce((a, b) => a + b.a, 0);
    const hi = Math.max(...row.map(r => r.a));
    const lo = Math.min(...row.map(r => r.a));
    return Math.max((side * side * hi) / (s * s), (s * s) / (side * side * lo));
  }}

  function squarify(mods, x, y, w, h) {{
    const total = mods.reduce((a, m) => a + m.items.length, 0);
    if (!total) return [];
    const scale = (w * h) / total;
    const rem = [...mods].sort((a, b) => b.items.length - a.items.length).map(m => ({{ a: m.items.length * scale, m }}));
    const out = [];
    let rx = x, ry = y, rw = w, rh = h, row = [];
    const flush = () => {{
      const area = row.reduce((s, r) => s + r.a, 0);
      if (rw >= rh) {{
        const bw = area / rh;
        let cy = ry;
        for (const r of row) {{
          const bh = r.a / bw;
          out.push({{ x: rx, y: cy, w: bw, h: bh, m: r.m }});
          cy += bh;
        }}
        rx += bw; rw -= bw;
      }} else {{
        const bh = area / rw;
        let cx = rx;
        for (const r of row) {{
          const bw = r.a / bh;
          out.push({{ x: cx, y: ry, w: bw, h: bh, m: r.m }});
          cx += bw;
        }}
        ry += bh; rh -= bh;
      }}
      row = [];
    }};
    while (rem.length) {{
      const side = Math.min(rw, rh);
      if (!row.length || worst([...row, rem[0]], side) <= worst(row, side)) row.push(rem.shift());
      else flush();
    }}
    if (row.length) flush();
    return out;
  }}

  function layoutCells(container, mod) {{
    container.innerHTML = "";
    const cw = Math.max(8, container.clientWidth);
    const ch = Math.max(8, container.clientHeight);
    const ordered = [...mod.items].sort((a, b) => statusOrder[a.status] - statusOrder[b.status]);
    let bestCols = 1, bestSize = 0;
    for (let cols = 1; cols <= ordered.length; cols++) {{
      const rows = Math.ceil(ordered.length / cols);
      const size = Math.min(cw / cols, ch / rows);
      if (size > bestSize) {{ bestSize = size; bestCols = cols; }}
    }}
    const rows = Math.ceil(ordered.length / bestCols);
    const ox = (cw - bestCols * bestSize) * 0.5;
    const oy = (ch - rows * bestSize) * 0.5;
    const gap = bestSize >= 10 ? 1.2 : (bestSize >= 6 ? 1 : 0.7);
    const draw = Math.max(1.2, bestSize - gap);
    ordered.forEach((it, i) => {{
      const col = i % bestCols, row = Math.floor(i / bestCols);
      const el = document.createElement("div");
      el.className = "cell " + it.status;
      if (!matchesItem(mod, it)) el.classList.add("dim");
      el.style.left = (ox + col * bestSize + gap * 0.5) + "px";
      el.style.top = (oy + row * bestSize + gap * 0.5) + "px";
      el.style.width = draw + "px";
      el.style.height = draw + "px";
      el.addEventListener("mousemove", e => showTip(e, mod, it));
      el.addEventListener("mouseleave", hideTip);
      container.appendChild(el);
    }});
  }}

  function matchesItem(mod, it) {{
    if (activeFilter !== "all" && it.status !== activeFilter) return false;
    if (!searchQuery) return true;
    const q = searchQuery;
    return mod.label.toLowerCase().includes(q)
      || it.name.toLowerCase().includes(q)
      || (it.note && it.note.toLowerCase().includes(q))
      || (it.path && it.path.toLowerCase().includes(q));
  }}

  const tooltip = document.getElementById("tooltip");
  function showTip(e, mod, it) {{
    tooltip.innerHTML = "";
    const mc = counts([mod]);
    const head = document.createElement("div");
    head.className = "tt-mod";
    head.textContent = `${{mod.label}} · ${{mc.done}}/${{mc.total}} done (${{pct(mc.done + mc.wip * 0.5, mc.total)}})`;
    const name = document.createElement("div");
    name.className = "tt-name";
    name.textContent = it.name;
    const st = document.createElement("div");
    const badge = document.createElement("span");
    badge.className = "badge " + it.status;
    badge.textContent = statusLabel[it.status];
    st.appendChild(badge);
    tooltip.append(head, name, st);
    if (it.note) {{
      const n = document.createElement("div");
      n.style.marginTop = "4px";
      n.textContent = it.note;
      tooltip.appendChild(n);
    }}
    if (it.path) {{
      const p = document.createElement("div");
      p.style.marginTop = "3px";
      const c = document.createElement("code");
      c.textContent = it.path;
      p.appendChild(c);
      tooltip.appendChild(p);
    }}
    tooltip.style.display = "block";
    tooltip.style.left = Math.min(window.innerWidth - 295, e.clientX + 14) + "px";
    tooltip.style.top = Math.min(window.innerHeight - 130, e.clientY + 14) + "px";
  }}
  function hideTip() {{ tooltip.style.display = "none"; }}

  function makeBox(mod, posStyle) {{
    const el = document.createElement("div");
    el.className = "mod" + (mod.id === selectedModId ? " selected" : "");
    if (!mod.items.some(it => matchesItem(mod, it))) el.classList.add("dim");
    if (posStyle) Object.assign(el.style, posStyle);
    const h = document.createElement("div");
    h.className = "mod-h";
    h.textContent = mod.label;
    const body = document.createElement("div");
    body.className = "mod-cells";
    body.dataset.modId = mod.id;
    el.append(h, body);
    el.addEventListener("click", () => {{
      selectedModId = mod.id;
      renderAll();
      document.getElementById("detail-panel").scrollIntoView({{ behavior: "smooth", block: "nearest" }});
    }});
    return el;
  }}

  function reflowCells() {{
    for (const body of document.querySelectorAll(".mod-cells")) {{
      const mod = data.modules.find(m => m.id === body.dataset.modId);
      if (mod) layoutCells(body, mod);
    }}
  }}

  function renderDetail() {{
    const mod = data.modules.find(m => m.id === selectedModId) || data.modules[0];
    const panel = document.getElementById("detail-panel");
    const c = counts([mod]);
    panel.innerHTML = "";
    const h2 = document.createElement("h2");
    h2.textContent = `${{mod.label}} — ${{pct(c.done + c.wip * 0.5, c.total)}} (${{c.done}}/${{c.total}} done${{c.wip ? ", " + c.wip + " in progress" : ""}})`;
    const p = document.createElement("p");
    p.textContent = mod.summary;
    const tbl = document.createElement("table");
    tbl.innerHTML = "<thead><tr><th>Status</th><th>Feature</th><th>Notes / Source</th></tr></thead>";
    const tb = document.createElement("tbody");
    for (const it of mod.items) {{
      if (!matchesItem(mod, it) && (activeFilter !== "all" || searchQuery)) continue;
      const tr = document.createElement("tr");
      const tdS = document.createElement("td");
      const b = document.createElement("span");
      b.className = "badge " + it.status;
      b.textContent = statusLabel[it.status];
      tdS.appendChild(b);
      const tdN = document.createElement("td");
      tdN.textContent = it.name;
      const tdP = document.createElement("td");
      if (it.note) tdP.append(it.note + (it.path ? " · " : ""));
      if (it.path) {{
        const code = document.createElement("code");
        code.textContent = it.path;
        tdP.appendChild(code);
      }}
      tr.append(tdS, tdN, tdP);
      tb.appendChild(tr);
    }}
    tbl.appendChild(tb);
    panel.append(h2, p, tbl);
  }}

  function renderAll() {{
    const all = counts(data.modules);
    document.getElementById("overall-text").textContent =
      `Raycast features*: ${{pct(all.done + all.wip * 0.5, all.total)}} (${{all.done}}/${{all.total}} done${{all.wip ? ", " + all.wip + " in progress" : ""}})`;
    document.getElementById("legend").innerHTML =
      `<span><i class="swatch" style="background:var(--done)"></i>Complete (${{all.done}})</span>` +
      `<span><i class="swatch" style="background:var(--wip)"></i>In Progress (${{all.wip}})</span>` +
      `<span><i class="swatch" style="background:var(--planned)"></i>Planned (${{all.planned}})</span>`;
    document.getElementById("bar-done").style.width = (all.done / all.total * 100) + "%";
    document.getElementById("bar-wip").style.width = (all.wip / all.total * 100) + "%";

    const byTier = {{ large: [], medium: [], small: [] }};
    for (const m of data.modules) byTier[m.tier].push(m);

    for (const tier of ["large", "medium"]) {{
      const tc = counts(byTier[tier]);
      const label = data.tiers.find(t => t.id === tier).label;
      document.getElementById("title-" + tier).textContent =
        `${{label}}: ${{pct(tc.done + tc.wip * 0.5, tc.total)}} (${{tc.done}}/${{tc.total}})`;
      const host = document.getElementById("map-" + tier);
      host.innerHTML = "";
      for (const r of squarify(byTier[tier], 0, 0, 508, 330)) {{
        host.appendChild(makeBox(r.m, {{
          left: (r.x / 508 * 100) + "%",
          top: (r.y / 330 * 100) + "%",
          width: (r.w / 508 * 100) + "%",
          height: (r.h / 330 * 100) + "%",
        }}));
      }}
    }}

    const sc = counts(byTier.small);
    document.getElementById("title-small").textContent =
      `Small features: ${{pct(sc.done + sc.wip * 0.5, sc.total)}} (${{sc.done}}/${{sc.total}})`;
    const smallHost = document.getElementById("map-small");
    smallHost.innerHTML = "";
    for (const m of byTier.small) {{
      smallHost.appendChild(makeBox(m, null));
    }}

    reflowCells();
    renderDetail();
  }}

  window.addEventListener("resize", reflowCells);

  document.getElementById("status-filters").addEventListener("click", e => {{
    const btn = e.target.closest("button[data-filter]");
    if (!btn) return;
    activeFilter = btn.dataset.filter;
    for (const b of document.querySelectorAll("#status-filters button")) {{
      b.classList.toggle("active", b === btn);
    }}
    renderAll();
  }});
  document.getElementById("search").addEventListener("input", e => {{
    searchQuery = e.target.value.trim().toLowerCase();
    renderAll();
  }});

  renderAll();
}})();
</script>
</body>
</html>
"""


def build_readme_block(data: dict) -> str:
    done, wip, planned, total = count_items(data["modules"])
    overall = pct(done + wip * 0.5, total)
    tiers_by_id = {t["id"]: t["label"] for t in data["tiers"]}
    pages_url = data["pages_url"]
    lines = [
        MARKER_START,
        f"> **Overall Parity:** **{overall}** (`{done}` complete · `{wip}` in progress · `{planned}` planned — `{total}` tracked non-AI Raycast features across `{len(data['modules'])}` modules)*",
        ">",
        f"> Interactive map: [Live Progress Map]({pages_url}) (source of truth: [`docs/progress.json`](docs/progress.json))",
        "",
        f'<a href="{pages_url}">',
        '<picture>',
        '  <source media="(prefers-color-scheme: dark)" srcset="docs/progress-dark.svg" />',
        '  <source media="(prefers-color-scheme: light)" srcset="docs/progress-light.svg" />',
        f'  <img alt="Atlas Raycast Port Progress: {done}/{total} complete, {wip} in progress ({overall} parity)" src="docs/progress-dark.svg" width="100%" />',
        '</picture>',
        '</a>',
        "",
        f"<sub>*Tracked denominator covers known non-AI Raycast sub-features declared in <code>docs/progress.json</code>; parity counts Complete as <code>1.0</code>, In Progress as <code>0.5</code>, and Planned as <code>0.0</code>. Regenerate with <code>python tools/progress.py</code>.</sub>",
        "",
        "<details>",
        f"<summary><strong>Detailed Feature Breakdown ({total} Tracked Features across {len(data['modules'])} Modules)</strong></summary>",
        "",
    ]

    for tier_id in ("large", "medium", "small"):
        mods = [m for m in data["modules"] if m["tier"] == tier_id]
        td, tw, _tp, tt = count_items(mods)
        lines.append(f"### {tiers_by_id[tier_id]} (`{td}/{tt}` done · `{pct(td + tw * 0.5, tt)}`)")
        lines.append("")
        lines.append("| Module | Progress | Done | In Progress | Planned | Summary |")
        lines.append("|---|---:|---:|---:|---:|---|")
        for mod in mods:
            md, mw, mp, mt = count_items([mod])
            lines.append(
                f"| `{mod['label']}` | {pct(md + mw * 0.5, mt)} | {md} | {mw} | {mp} | {mod['summary']} |"
            )
        lines.append("")

    lines.append("</details>")
    lines.append(MARKER_END)
    return "\n".join(lines)


def update_readme(readme_text: str, block: str) -> str:
    if MARKER_START in readme_text and MARKER_END in readme_text:
        before, rest = readme_text.split(MARKER_START, 1)
        _, after = rest.split(MARKER_END, 1)
        return before + block + after
    raise ValueError(f"README.md missing {MARKER_START} / {MARKER_END} markers")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Fail if generated files are stale")
    args = parser.parse_args()

    data = load_data()
    expected = {
        SVG_DARK_PATH: build_svg(data, "dark"),
        SVG_LIGHT_PATH: build_svg(data, "light"),
        HTML_PATH: build_html(data),
        README_PATH: update_readme(README_PATH.read_text(encoding="utf-8"), build_readme_block(data)),
    }

    stale: list[str] = []
    for path, content in expected.items():
        current = path.read_text(encoding="utf-8") if path.exists() else None
        if current != content:
            stale.append(str(path.relative_to(ROOT)))
            if not args.check:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8", newline="\n")

    if args.check and stale:
        print("Stale progress artifacts (run `python tools/progress.py`):", file=sys.stderr)
        for item in stale:
            print(f"  - {item}", file=sys.stderr)
        return 1

    done, wip, planned, total = count_items(data["modules"])
    state = "up to date" if not stale else ("updated " + ", ".join(stale))
    print(f"Raycast progress ({done}/{total} done, {wip} wip, {planned} planned — {pct(done + wip * 0.5, total)}): {state}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
