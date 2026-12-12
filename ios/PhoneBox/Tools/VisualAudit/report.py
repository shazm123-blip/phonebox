"""Run in build/Parity. Compare complete panel captures, never crop or scale."""
import csv
import io
import json
from pathlib import Path
import subprocess
import sys

pages = ["首页", "额度", "会话与 GitHub", "系统", "进程", "音乐与天气"]
cases = [dim + str(i) for dim in "LP" for i in range(len(pages))]
colors = ["#e8edf2", "#b4d6dc", "#5596a8", "#235b77", "#12334e"]


def compare(label, ref, test, heat=False):
    cmd = ["../compare-panels"]
    if heat:
        cmd.extend(["--tiles", "."])
    for prefix in (ref, test):
        if set(Path().glob(prefix + "[LP]*.png")) != {Path(prefix + k + ".png") for k in cases}:
            sys.exit("Expected exactly six pages in both orientations for " + prefix)
    for k in cases:
        cmd.extend([ref + k + ".png", test + k + ".png"])
    result = subprocess.run(cmd, stdout=subprocess.PIPE, text=True)
    if result.returncode not in (0, 1):
        sys.exit("Comparison error")
    rows = list(csv.DictReader(io.StringIO(result.stdout)))
    if len(rows) != len(cases):
        sys.exit("Incomplete results")
    for k, row in zip(cases, rows):
        dims = (2048, 1448) if k.startswith("L") else (1536, 1960)
        if (int(row["width"]), int(row["height"])) != dims:
            sys.exit("Unexpected dimensions for " + k)
    Path(label + ".csv").write_text(result.stdout)
    total = sum(int(row["pixels"]) for row in rows)
    changes = sum(int(row["changedRGBA"]) for row in rows)
    large = sum(int(row["maxChannelDeltaGT8"]) for row in rows)
    mae = sum(int(row["pixels"]) * float(row["meanAbsRGB"]) for row in rows) / total
    print(f"{label}: {total-changes:,}/{total:,} exact ({1-changes/total:.4%}), "
          f"{changes:,} changed, {large:,} above 8 ({large/total:.4%}), MAE {mae:.5f}")
    return rows, changes


def heatmap(rows):
    svg = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 996 1312" width="996" height="1312" '
           'font-family="-apple-system,sans-serif" fill="#183147">',
           '<rect width="996" height="1312" fill="#fafaf9"/>',
           '<text x="28" y="42" font-weight="bold" font-size="24">PhoneBox · 原版与 SwiftUI 的像素差异</text>',
           '<text x="28" y="73" font-size="15">每格 64 × 64 像素，边缘按实际大小计算。'
           '颜色表示任一通道相差超过 8 级的像素比例。最浅色仍可能有细微差异。</text>']
    paths = [[] for _ in colors]
    for i, legend in enumerate(["0%", "≤ 1%", "≤ 5%", "≤ 20%", "超过 20%"]):
        svg.append(f'<rect x="{28+i*122}" y="94" width="20" height="16" fill="{colors[i]}"/>'
                   f'<text x="{55+i*122}" y="107" font-size="14">{legend}</text>')
    for case, row in zip(cases, rows):
        i, wide = int(case[1:]), case[0] == "L"
        x = (28 if wide else 64) + i % 3 * 322
        y = (164 + i // 3 * 247) if wide else (666 + i // 3 * 332)
        title = pages[i] + (" · 横屏" if wide else " · 竖屏")
        svg.append(f'<text x="{x}" y="{y-12}" font-size="16" font-weight="600">{title}</text>')
        width, height = int(row["width"]), int(row["height"])
        counts = json.loads(Path(row["image"] + ".tiles.json").read_text())
        if sum(counts) != int(row["maxChannelDeltaGT8"]):
            sys.exit("Tile total mismatch")
        for j, top in enumerate(range(0, height, 64)):
            h = min(64, height-top)
            start, previous = 0, None
            for left in range(0, width+1, 64):
                index = None
                if left < width:
                    count = counts[(top//64)*(width//64) + left//64]
                    index = sum(count / (64*h) > threshold for threshold in (0, .01, .05, .20))
                if previous != index:
                    if previous is not None:
                        w = (left-start)*9//64
                        paths[previous].append(f"M{x+start*9//64} {y+9*j}h{w}v{9*h/64:g}h-{w}z")
                    start, previous = left, index
    for color, parts in zip(colors, paths):
        svg.append(f'<path fill="{color}" d="{"".join(parts)}"/>')
    Path("VISUAL_DIFF.svg").write_text("\n".join(svg + ["</svg>", ""]))


def run():
    _, baseline = compare("repeat", "old", "repeat")
    _, native = compare("stable", "new", "check")
    if baseline or native:
        print("Unstable snapshots. Inspect repeat.csv and stable.csv. Parity check failed.", file=sys.stderr)
        compare("crosscheck", "repeat", "check")
    before, _ = compare("before", "old", "before")
    after, changed = compare("new", "old", "new", True)
    heatmap(after)
    for case, a, b in zip(cases, before, after):
        orientation = "横屏" if case[0] == "L" else "竖屏"
        old, new, total = int(a["changedRGBA"]), int(b["changedRGBA"]), int(b["pixels"])
        print(f'| {pages[int(case[1:])]} | {orientation} | {old:,} | {new:,} | {1-new/total:.3%} | '
              f'{int(b["maxChannelDeltaGT8"]):,} | {float(a["meanAbsRGB"]):.4f} | {float(b["meanAbsRGB"]):.4f} |')
    return 1 if changed or baseline or native else 0


if __name__ == "__main__":
    sys.exit(run())

