"""Check routing coverage against the repository's real widget catalog and Rust phone routes.

This intentionally only checks dispatch. It never calls the agent or marks actions as working.
"""
import json
import re
from pathlib import Path

ios = Path(__file__).resolve().parents[1]
root = ios.parents[1]
panel = ios / "PhoneBox/Panel"
kit = ios / "PhoneBoxKit/Sources/PhoneBoxKit"
catalog = json.loads((root / "agent/PhoneBox.Agent/widgets.json").read_text())
known = {item["type"] for item in catalog}


def cases(src):
    return {token for group in re.findall(r'\bcase\s+((?:"[\w-]+"[\s,]*)+):', src)
            for token in re.findall(r'"([\w-]+)"', group)}


native = cases((panel / "PanelWidget.swift").read_text().split("default:", 1)[0])
deck_source = (panel / "DeckCard.swift").read_text()
groups, controls = deck_source.split("private static let kinds:", 1)[1].split("static func handles", 1)
deck = set(re.findall(r'"([\w-]+)"\s*:', groups))
deck.update(re.findall(r'"([\w-]+)"', controls.split("private func command", 1)[0]))
integration = (panel / "IntegrationCard.swift").read_text()
custom = cases(integration.split("private var endpoint:", 1)[1].split("default:", 1)[0])
routes = dict(re.findall(r'"([\w-]+)"\s*:\s*"([\w/-]+)"', (kit / "PanelRuntime.swift").read_text().split("let endpoints:", 1)[1].split("\n    ]", 1)[0]))
services = set(routes) | custom
rendered = cases(integration)
rendered.update(re.findall(r'type == "([\w-]+)"', integration))
rendered.update(t for t in services if t.startswith(("discord", "obs-")))
missing = (known - native - deck - services) | (services - rendered)
duplicates = (native & services) | (native & deck) | (deck & services)
rust = (root / "rust/app/src/units/mod.rs").read_text()
lan = (root / "rust/pb-tls/src/lan.rs").read_text().split("pub fn allowed_over_lan", 1)[1]
exact, segments = lan.split("const SEGMENTS:", 1)
prefixes = re.findall(r'"(/api/[\w/-]+)"', segments.split("];", 1)[0])
paths = set(routes.values()) | {"controls/state", "controls/levels", "config", "work", "quotas", "ai-usage", "thermal",
                                "ha/states", "camera", "calendar", "media", "lyrics", "spectrum",
                                "computer-time", "console", "guba", "state", "stocks/minutes"}
invalid = []
for path in sorted(paths):
    url = "/api/" + path
    if f'"{url}"' not in rust or not (f'"{url}"' in exact or url in prefixes or any(
            url.startswith(prefix + "/") for prefix in prefixes)):
        invalid.append(path)
print(f"Catalog {len(known)} / panel {len(known & native)} / deck {len(known & deck)} / services {len(known & services)}")
print(f"Missing dispatch {sorted(missing)}, duplicate dispatch {sorted(duplicates)}")
print(f"Rust routes and phone access checked {len(paths)}, unmatched {invalid}")
if missing or duplicates or invalid:
    raise SystemExit(1)
