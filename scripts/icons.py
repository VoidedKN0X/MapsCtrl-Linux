#!/usr/bin/env python3
"""Turns MapsCtrl's icon drawings (data/icons/src/*.svg, strokes and fills) into fill-only symbolic SVGs
in data/icons/scalable/actions: GTK's symbolic icon renderer draws fills only. Strokes become one quad per
segment plus a disc at every point (round caps and joins), all with the same winding, so the nonzero fill
rule unites them."""
import math, os, re, sys

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "data", "icons")

def tokens(d):
    for m in re.finditer(r"[A-Za-z]|-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?", d):
        yield m.group(0)

def arc_points(x1, y1, rx, ry, phi, fa, fs, x2, y2, steps=24):
    if rx == 0 or ry == 0:
        return [(x2, y2)]
    phi = math.radians(phi)
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    x1p = math.cos(phi) * dx + math.sin(phi) * dy
    y1p = -math.sin(phi) * dx + math.cos(phi) * dy
    rx, ry = abs(rx), abs(ry)
    lam = x1p**2 / rx**2 + y1p**2 / ry**2
    if lam > 1:
        rx *= math.sqrt(lam); ry *= math.sqrt(lam)
    num = rx**2 * ry**2 - rx**2 * y1p**2 - ry**2 * x1p**2
    den = rx**2 * y1p**2 + ry**2 * x1p**2
    co = math.sqrt(max(0, num / den)) if den else 0
    if fa == fs:
        co = -co
    cxp, cyp = co * rx * y1p / ry, -co * ry * x1p / rx
    cx = math.cos(phi) * cxp - math.sin(phi) * cyp + (x1 + x2) / 2
    cy = math.sin(phi) * cxp + math.cos(phi) * cyp + (y1 + y2) / 2
    ang = lambda ux, uy, vx, vy: math.atan2(ux * vy - uy * vx, ux * vx + uy * vy)
    t1 = ang(1, 0, (x1p - cxp) / rx, (y1p - cyp) / ry)
    dt = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry)
    if not fs and dt > 0:
        dt -= 2 * math.pi
    elif fs and dt < 0:
        dt += 2 * math.pi
    out = []
    n = max(2, int(abs(dt) / (2 * math.pi) * 48))
    for i in range(1, n + 1):
        t = t1 + dt * i / n
        out.append((cx + rx * math.cos(phi) * math.cos(t) - ry * math.sin(phi) * math.sin(t),
                    cy + rx * math.sin(phi) * math.cos(t) + ry * math.cos(phi) * math.sin(t)))
    return out

def flatten(d):
    """Polylines of a path: [(points, closed)]."""
    toks = list(tokens(d)); i = 0
    lines, cur, x, y, sx, sy, cmd = [], [], 0.0, 0.0, 0.0, 0.0, None
    def num():
        nonlocal i
        v = float(toks[i]); i += 1; return v
    while i < len(toks):
        if re.match(r"[A-Za-z]", toks[i]):
            cmd = toks[i]; i += 1
        c = cmd
        rel = c.islower(); C = c.upper()
        if C == "M":
            nx, ny = num(), num()
            if rel: nx += x; ny += y
            if len(cur) > 1: lines.append((cur, False))
            x, y = nx, ny; sx, sy = x, y; cur = [(x, y)]
            cmd = "l" if rel else "L"
        elif C == "L":
            nx, ny = num(), num()
            if rel: nx += x; ny += y
            x, y = nx, ny; cur.append((x, y))
        elif C == "H":
            nx = num(); x = nx + (x if rel else 0); cur.append((x, y))
        elif C == "V":
            ny = num(); y = ny + (y if rel else 0); cur.append((x, y))
        elif C == "C":
            p = [num() for _ in range(6)]
            if rel: p = [p[k] + (x if k % 2 == 0 else y) for k in range(6)]
            x0, y0 = x, y
            for k in range(1, 17):
                t = k / 16
                bx = (1-t)**3*x0 + 3*(1-t)**2*t*p[0] + 3*(1-t)*t**2*p[2] + t**3*p[4]
                by = (1-t)**3*y0 + 3*(1-t)**2*t*p[1] + 3*(1-t)*t**2*p[3] + t**3*p[5]
                cur.append((bx, by))
            x, y = p[4], p[5]
        elif C == "A":
            rx, ry, phi, fa, fs, nx, ny = num(), num(), num(), num(), num(), num(), num()
            if rel: nx += x; ny += y
            cur.extend(arc_points(x, y, rx, ry, phi, int(fa), int(fs), nx, ny))
            x, y = nx, ny
        elif C == "Z":
            cur.append((sx, sy)); lines.append((cur, True)); cur = [(sx, sy)]; x, y = sx, sy
        else:
            raise ValueError("unsupported " + c)
    if len(cur) > 1: lines.append((cur, False))
    return lines

def f(v): return f"{v:.3f}".rstrip("0").rstrip(".")

def ring(pts):
    """A closed subpath, turned clockwise (positive area in SVG's y-down space)."""
    a = sum(pts[k][0] * pts[(k + 1) % len(pts)][1] - pts[(k + 1) % len(pts)][0] * pts[k][1] for k in range(len(pts)))
    if a < 0: pts = pts[::-1]
    return "M" + " L".join(f"{f(px)},{f(py)}" for px, py in pts) + " Z"

def stroke_to_fill(d, w):
    r = w / 2; out = []
    for pts, _ in flatten(d):
        for (ax, ay), (bx, by) in zip(pts, pts[1:]):
            L = math.hypot(bx - ax, by - ay)
            if L < 1e-6: continue
            nx, ny = -(by - ay) / L * r, (bx - ax) / L * r
            out.append(ring([(ax + nx, ay + ny), (bx + nx, by + ny), (bx - nx, by - ny), (ax - nx, ay - ny)]))
        for px, py in pts:
            out.append(ring([(px + r * math.cos(t * math.pi / 8), py + r * math.sin(t * math.pi / 8)) for t in range(16)]))
    return " ".join(out)

def convert(svg):
    paths = []
    for m in re.finditer(r"<path ([^>]*)/>", svg):
        attrs = m.group(1)
        d = re.search(r'd="([^"]*)"', attrs).group(1)
        if "stroke:" in attrs or 'stroke="' in attrs:
            w = float(re.search(r'stroke-width="([^"]*)"', attrs).group(1))
            paths.append(f'<path fill="#000000" d="{stroke_to_fill(d, w)}"/>')
        else:
            rule = ' fill-rule="evenodd"' if "evenodd" in attrs else ""
            paths.append(f'<path fill="#000000"{rule} d="{d}"/>')
    return '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">' + "".join(paths) + "</svg>\n"

def main():
    src = os.path.join(HERE, "src"); dst = os.path.join(HERE, "scalable", "actions")
    os.makedirs(dst, exist_ok=True)
    for n in sorted(os.listdir(src)):
        if n.endswith(".svg"):
            open(os.path.join(dst, n), "w").write(convert(open(os.path.join(src, n)).read()))

if __name__ == "__main__":
    main()
