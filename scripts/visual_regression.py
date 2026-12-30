"""Native screenshot smoke tests. Requires a graphical session and Pillow."""
import os
import json
import zipfile
import argparse
import shutil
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
    ("diagnose", {"LANGUAGE":"en", "THEME":"light", "HIGH_CONTRAST":"1"}),
    ("server", {"LANGUAGE":"en"}),
    ("quests", {}),
    ("port", {}),
    ("calendar", {}),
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


def fixture(root):
    mc = root / "minecraft"
    version = "fabric-loader-0.16.10-1.20.1"
    (mc / "versions" / version).mkdir(parents=True)
    profile = {"name": "Packpilot RC", "lastVersionId": version, "gameDir": str(mc)}
    (mc / "launcher_profiles.json").write_text(json.dumps({"profiles": {"test": profile}}))
    mods = {
        "CameraOverhaul-neoforge-1.jar": {"id":"camera", "version":"1", "depends":{"cloth_config":">=16.0.0"}},
        "cloth-config.jar": {"id":"cloth_config", "version":"15.0.140"},
    }
    for name, meta in mods.items():
        with zipfile.ZipFile(mc / "mods" / name, "w") as archive:
            archive.writestr("fabric.mod.json", json.dumps(meta))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", type=Path, help="Keep the synthetic PNGs for manual review")
    output = parser.parse_args().output
    if output:
        output.mkdir(parents=True, exist_ok=True)
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("PACKPILOT_", "MBL_"))}
    with tempfile.TemporaryDirectory(prefix="packpilot-rc-") as temp:
        root = Path(temp)
        for folder in ("data", "minecraft/mods", "prism", "home", "cache"):
            (root / folder).mkdir(parents=True)
        fixture(root)
        for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME",
                    "XDG_DATA_HOME", "XDG_CACHE_HOME"):
            env[key] = str(root / ("cache" if "CACHE" in key else "home"))
        for index, (view, overrides) in enumerate(CASES):
            options = dict(DATA_DIR="data", MCDIR="minecraft", VISUAL_TEST="1",
                           VIEW=view, THEME="dark", LANGUAGE="pt-BR")
            options.update(overrides)
            child = dict(env, **{"PACKPILOT_" + k: v for k, v in options.items()})
            name = f"{index}-{view}.png"
            subprocess.run([str(BINARY), "--screenshot", name, "--size=1360x800"],
                           cwd=root, env=child, check=True, timeout=90)
            print(f"PASS {name} 1360x800 {verify(root / name)} bytes", flush=True)
            if output:
                shutil.copyfile(root / name, output / name)
    if root.exists():
        raise RuntimeError("Temporary directory still exists")
    print(f"PASS {len(CASES)}/{len(CASES)}; temporary directory removed")


if __name__ == "__main__":
    main()
