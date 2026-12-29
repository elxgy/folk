# Folk Widget Design Sheet

A `ui` widget renders natively inside Folk's right workspace panel (**Overview → Widgets**), inheriting the active theme (dark or light), fonts, radii, and spacing. Live widget data is never added to model context.

## 1. Visual direction (T3 Code × Folk aesthetic)

Design widgets like precision desktop instruments — calm, scannable, and borderless:

- **Spatial budget**: The right panel is `260–384 px` wide (default `384 px`, `~360 px` inner). Keep widgets compact (`80–260 px` tall). `row` stacks automatically if any column drops under `64 px`; `grid` reduces columns below `72 px`.
- **No redundant headers**: The sidebar already renders the widget's name above its body. Do not repeat the widget name as a `title` inside the layout.
- **Borderless hierarchy**: Separate groups with spacing (`gap: 8–12`) or a single `divider`, and use `surface` (`tone: "subtle"`) sparingly for a hero group. Never nest `surface` inside `surface`.
- **Neutral-first color discipline**: Routine labels are `muted`, routine numbers are `ink`/`soft`, routine bars/lines are `accent` or `muted`. Reserve `ok`, `warn`, and `danger` for real status signals or automatic thresholds (`warn_at: 75`, `danger_at: 90`). Never make rainbow dashboards.
- **No emoji clutter or filler prose**: Use crisp 1–3 word labels, tabular numbers with units (`18.4 GB`, `68°C`, `76%`), and built-in `icon` names or clean `svg` art.
- **Use purpose-built nodes**:
  - Label on left, value on right → use `kv` (never a `row` of two `text` nodes).
  - Progress bar with current value → use `progress.value_text` (never a separate row above it).
  - Equal KPI tiles → use `grid` of `metric` nodes.
  - Asymmetric split (e.g. a gauge beside 3 stats) → use `row` with `weights` and `align: "center"`.

## 2. Pattern picker

| Goal | Recommended composition |
| --- | --- |
| Single utilization metric (VRAM, GPU, battery, temp) | `row` (`weights: [1.0, 1.3]`, `align: "center"`) with `gauge` (`arc` or `semi`, `warn_at`, `danger_at`, `ticks: true`) + `column` of 2–4 `kv` rows |
| Resource breakdown (VRAM weights / KV / free, disk) | `progress` with `segments` + `value_text` |
| Trend or history | `chart` (`style: "area"`, explicit `min`/`max`, `unit`, `value_text`) |
| Multi-KPI overview | `grid` (`columns: 2`, `gap: 8`) of `metric` nodes |
| Weather, clock, topology, custom dial, bespoke art | `svg` node (`markup` or `.svg` `file`) using `var(--*)` theme colors + `{{bindings}}` |
| Agent workflow shortcut | Concise `kv`/`badge` status + 1–2 `button`s (`style: "subtle"`, `icon`, action `compose` / `open_file` / `refresh`) |

## 3. Native layout nodes (`"version": 1` on root only)

| Type | Required | Optional |
| --- | --- | --- |
| `column` | `children` (1..32) | `gap` (0..48) |
| `row` | `children` (1..32) | `gap` (0..48), `align` (`start`\|`center`\|`end`), `weights` (positive numbers matching `children`) |
| `grid` | `children` (1..32) | `columns` (2..4, default 2), `gap` (0..48) |
| `surface` | `children` (1..32) | `gap` (0..48), `padding` (0..24), `tone` (`subtle`\|`raised`\|`accent`\|`ok`\|`warn`\|`danger`\|binding) |
| `divider` | — | `margin` (0..24) |
| `spacer` | `height` (0..240) | — |
| `repeat` | `items` (array/binding), `template` | `gap` (0..48); template reads `{{item.key}}` |
| `text` | `text` | `size` (`caption`\|`body`\|`subtitle`\|`title`\|`display`), `tone`, `mono`, `align` (`left`\|`center`\|`right`), `wrap` |
| `metric` | `label`, `value` | `unit`, `sublabel`, `delta`, `tone`, `delta_tone`, `size` (`compact`\|`default`\|`large`), `align` (`left`\|`center`) |
| `kv` | `label`, `value` | `tone`, `dot` (tone/binding), `mono` (default true) |
| `badge` | `text` | `tone` (`neutral`\|`muted`\|`accent`\|`ok`\|`warn`\|`danger`\|binding), `dot` (bool) |
| `icon` | `name` | `size` (10..48), `tone` |
| `gauge` | `value` | `min` (0), `max` (100), `style` (`arc`\|`semi`\|`ring`), `size` (56..220), `thickness` (4..20), `label`, `value_text`, `sublabel`, `tone`, `warn_at` (0..100%), `danger_at` (0..100%), `ticks` (bool) |
| `progress` | `value` or `segments` | `max` (100), `label`, `value_text`, `height` (3..14), `tone`, `warn_at` (0..100%), `danger_at` (0..100%); each segment: `{value, tone?, label?}` |
| `chart` | `values` (numeric array/binding) | `style` (`line`\|`area`\|`bar`\|`spark`), `height` (20..240), `tone`, `label`, `value_text`, `unit`, `min`, `max`, `show_bounds` (bool) |
| `svg` | `markup` or `file` (`.svg`) | `height` (16..240), `width` (16..400), `align` (`left`\|`center`\|`right`), `label`, `tone` |
| `button` | `label`, `action` | `style` (`ghost`\|`subtle`\|`primary`), `icon`; `action`: `refresh`, `compose` (`text`), `open_file` (`path`, `line?`), `open_url` (`url`) |

- **Tones** (literal or `{{binding}}`): `default`, `muted`, `faint`, `accent`, `ok`, `warn`, `danger`.
- **Thresholds**: `warn_at` and `danger_at` are percentages (`0..100`) of the `(min..max)` span.
- **Built-in icons**: `cpu`, `gpu`, `memory`, `disk`, `thermometer`, `zap`, `activity`, `clock`, `sun`, `cloud`, `rain`, `wind`, `git-branch`, `terminal`, `folder`, `file`, `check`, `alert`, `info`, `globe`, `server`, `refresh`, `play`, `sparkles`, `gauge`.
- **Bindings**: Use `{{field}}` and nested dot paths `{{gpu.vram_gb}}` inside strings, numeric fields, tones, arrays, and SVG markup.

## 4. Native SVG vector canvas

When built-in nodes aren't enough (custom gauges, weather art, diagrams, clocks, icons), use `{"type": "svg", "height": 84, "markup": "<svg viewBox='0 0 120 84'>...</svg>"}` (or `"file": ".folk/widgets/art.svg"`).

- **Supported elements**: `<svg viewBox>`, `<g transform>`, `<path d>` (`M/m L/l H/h V/v C/c S/s Q/q T/t A/a Z/z`), `<circle>`, `<ellipse>`, `<rect rx ry>`, `<line>`, `<polyline>`, `<polygon>`, `<text x y font-size font-weight text-anchor>`.
- **Supported styling**: `fill`, `stroke`, `stroke-width`, `stroke-linecap="round"`, `stroke-dasharray`, `stroke-dashoffset`, `opacity`, `fill-opacity`, `stroke-opacity`, inline `style="..."`, transforms `translate` / `scale` / `rotate`.
- **Theme variables (always prefer over hard-coded hex!)**: `var(--ink)`, `var(--soft)`, `var(--muted)`, `var(--faint)`, `var(--accent)`, `var(--ok)`, `var(--warn)`, `var(--danger)`, `var(--track)`, `var(--hair)`, `var(--surface)`, `var(--bg)`, and `currentColor`.
- **Live bindings**: Any `{{path}}` inside SVG attributes or `<text>` updates automatically on data refresh (e.g. `stroke-dasharray="{{arc_len}} 200"` or `<text>{{temp}}°</text>`).

## 5. Gold-standard recipes

### A. GPU & VRAM gauge (NVIDIA / AMD sysfs fallback)

Provider command (`refresh_secs: 3`):
~~~sh
python3 -c 'import json,glob,shutil,subprocess
def nvidia():
 r=subprocess.run(["nvidia-smi","--query-gpu=name,memory.used,memory.total,utilization.gpu,temperature.gpu,power.draw","--format=csv,noheader,nounits"],capture_output=True,text=True,timeout=3)
 if r.returncode!=0 or not r.stdout.strip(): return None
 p=[x.strip() for x in r.stdout.splitlines()[0].split(",")]
 u,t=float(p[1])/1024,float(p[2])/1024
 return {"name":p[0].replace("NVIDIA GeForce ",""),"used_gb":round(u,1),"total_gb":round(t,1),"pct":round(u*100/max(t,0.1)),"util":int(float(p[3])),"temp":int(float(p[4])),"power":round(float(p[5]))}
def amd():
 for dev in sorted(glob.glob("/sys/class/drm/card*/device")):
  try:
   u=int(open(dev+"/mem_info_vram_used").read())/1073741824; t=int(open(dev+"/mem_info_vram_total").read())/1073741824
   util=int(open(dev+"/gpu_busy_percent").read()) if glob.glob(dev+"/gpu_busy_percent") else 0
   temps=glob.glob(dev+"/hwmon/hwmon*/temp1_input"); temp=int(open(temps[0]).read())//1000 if temps else 0
   return {"name":"AMD GPU","used_gb":round(u,1),"total_gb":round(t,1),"pct":round(u*100/max(t,0.1)),"util":util,"temp":temp,"power":0}
  except Exception: pass
 return None
d=(nvidia() if shutil.which("nvidia-smi") else None) or amd() or {"name":"No GPU","used_gb":0,"total_gb":1,"pct":0,"util":0,"temp":0,"power":0}
d["temp_tone"]="danger" if d["temp"]>=85 else ("warn" if d["temp"]>=75 else "ok")
print(json.dumps(d))'
~~~

Layout:
~~~json
{
  "version": 1,
  "type": "column",
  "gap": 8,
  "children": [
    {
      "type": "row",
      "gap": 12,
      "align": "center",
      "weights": [1.0, 1.35],
      "children": [
        {
          "type": "gauge",
          "value": "{{used_gb}}",
          "max": "{{total_gb}}",
          "style": "arc",
          "size": 112,
          "thickness": 8,
          "label": "VRAM",
          "value_text": "{{used_gb}} GB",
          "sublabel": "{{pct}}% of {{total_gb}}",
          "warn_at": 75,
          "danger_at": 90,
          "ticks": true
        },
        {
          "type": "column",
          "gap": 5,
          "children": [
            { "type": "badge", "text": "{{name}}", "tone": "neutral" },
            { "type": "kv", "label": "GPU load", "value": "{{util}}%" },
            { "type": "kv", "label": "Temp", "value": "{{temp}}°C", "dot": "{{temp_tone}}" },
            { "type": "kv", "label": "Power", "value": "{{power}} W" }
          ]
        }
      ]
    }
  ]
}
~~~

### B. Weather with theme-aware inline SVG

~~~json
{
  "version": 1,
  "type": "column",
  "gap": 8,
  "children": [
    {
      "type": "row",
      "gap": 10,
      "align": "center",
      "weights": [0.7, 1.3],
      "children": [
        {
          "type": "svg",
          "height": 54,
          "markup": "<svg viewBox='0 0 64 52'><circle cx='24' cy='20' r='9' fill='var(--warn)' fill-opacity='0.25' stroke='var(--warn)' stroke-width='2'/><path d='M 24 6 V 9 M 24 31 V 34 M 10 20 H 13 M 35 20 H 38 M 14 10 L 16.5 12.5 M 31.5 27.5 L 34 30 M 34 10 L 31.5 12.5' stroke='var(--warn)' stroke-width='1.8' stroke-linecap='round'/><path d='M 20 40 H 48 A 8 8 0 0 0 49 24.5 A 11 11 0 0 0 28 22 A 9 9 0 0 0 20 40 Z' fill='var(--surface)' stroke='var(--soft)' stroke-width='2'/></svg>"
        },
        {
          "type": "metric",
          "label": "{{location}}",
          "value": "{{temperature_c}}",
          "unit": "°C",
          "sublabel": "{{condition}} · {{humidity}}% humidity",
          "size": "large"
        }
      ]
    },
    { "type": "chart", "values": "{{hourly}}", "style": "area", "height": 42, "unit": "°", "label": "Next hours", "value_text": "H {{high}}° · L {{low}}°" }
  ]
}
~~~

### C. System monitor (clean bars + area chart)

~~~json
{
  "version": 1,
  "type": "column",
  "gap": 8,
  "children": [
    { "type": "progress", "label": "Memory", "value": "{{memory_pct}}", "value_text": "{{memory_used}} / {{memory_total}} GB", "warn_at": 75, "danger_at": 90 },
    { "type": "progress", "label": "Disk", "value": "{{disk_pct}}", "value_text": "{{disk_used}} / {{disk_total}} GB", "tone": "muted", "warn_at": 80, "danger_at": 92 },
    { "type": "chart", "values": "{{load_history}}", "style": "area", "min": 0, "height": 42, "label": "CPU load", "value_text": "{{load_1m}}" }
  ]
}
~~~

## 6. Authoring workflow & safety

- **Inspect before editing**: Call `widget(action="inspect", name="<id>")` first, then `widget(action="update", name="<id>", ...)` passing only changed fields.
- **Creating**: Call `widget(action="list")` to avoid collisions, then `widget(action="create", kind="ui", replace_existing=false, ...)`.
- **Keep complex widgets in files**:
  - **Project widgets (`scope: "project"`, default)**: Put larger layouts in `<workspace>/.folk/widgets/<name>.json` (referenced via `"file": ".folk/widgets/<name>.json"`) and providers in `<workspace>/.folk/widgets/<name>.py` or `.sh`.
  - **Global widgets (`scope: "global"`)**: Put layouts, SVGs, and providers in `~/.folk/widgets/<name>.json` (and `.py`/`.sh`) and reference them via `"file": ".folk/widgets/<name>.json"`. Folk resolves global `.folk/widgets/...` files from `~/.folk/widgets/` across every project and exposes `$FOLK_WIDGETS_DIR`, `$FOLK_HOME`, and `$FOLK_WORKSPACE` to provider commands.
- **Verify providers first**: Test any command you author with `bash` to confirm it exits 0 in under 8 seconds and prints one valid JSON object on stdout.
- **Never edit `widgets.json` directly**: Always use the `widget` tool. `cmd` providers require the user's click to enable (per workspace for project widgets; once per session across projects for global widgets); `compose` buttons append a draft and never auto-send.
