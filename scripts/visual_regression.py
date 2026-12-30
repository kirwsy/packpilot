"""Native screenshot smoke tests. Requires a graphical session and Pillow."""
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target" / "release" / ("packpilot.exe" if os.name == "nt" else "packpilot")
CASES = [
    ("chat", {}),
    ("catalog", {}),
    ("installed", {}),
    ("diagnose", {}),
    ("settings", {}),
    ("chat", {"THEME": "light", "HIGH_CONTRAST": "1"}),
    ("chat", {"ONBOARDING": "1"}),
]


def verify(path):
    size = path.stat().st_size
    with Image.open(path) as png:
        if png.format != "PNG" or png.size != (1360, 800) or size <= 10240:
            raise ValueError(f"Unexpected capture: {png.format}, {png.size}, {size} bytes")
        png.load()
        rgb = png.convert("RGB")
        if rgb.getcolors(16) is not None or max(b - a for a, b in rgb.getextrema()) < 32:
            raise ValueError("Blank or nearly uniform screenshot")
    return size


def main():
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("PACKPILOT_", "MBL_"))}
    with tempfile.TemporaryDirectory(prefix="packpilot-rc-") as temp:
        root = Path(temp)
        for folder in ("data", "minecraft/mods", "prism", "home", "cache"):
            (root / folder).mkdir(parents=True)
        for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME",
                    "XDG_DATA_HOME", "XDG_CACHE_HOME"):
            env[key] = str(root / ("cache" if "CACHE" in key else "home"))
        for index, (view, overrides) in enumerate(CASES):
            options = dict(DATA_DIR="data", MCDIR="minecraft", VISUAL_TEST="1",
                           VIEW=view, THEME="dark")
            options.update(overrides)
            child = dict(env, **{"PACKPILOT_" + k: v for k, v in options.items()})
            name = f"{index}-{view}.png"
            subprocess.run([str(BINARY), "--screenshot", name, "--size=1360x800"],
                           cwd=root, env=child, check=True, timeout=90)
            print(f"PASS {name} 1360x800 {verify(root / name)} bytes", flush=True)
    if root.exists():
        raise RuntimeError("Temporary directory still exists")
    print(f"PASS {len(CASES)}/{len(CASES)}; temporary directory removed")


if __name__ == "__main__":
    main()
