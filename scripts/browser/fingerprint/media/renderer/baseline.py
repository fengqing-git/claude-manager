"""Read recorded pristine inputs and compose all recipes without applying them."""
from functools import lru_cache
import sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "scripts/browser"))

@lru_cache(maxsize=1)
def recorded_overlay():
    import macos_pipeline as integration
    paths = sorted(set(integration.ADDITIONS) | {
        path for recipe in integration.RECIPES for path in recipe.PATHS})
    originals, state = integration.read_baseline(paths)
    desired = dict(integration.ADDITIONS)
    for recipe in integration.RECIPES:
        for path in recipe.PATHS:
            desired[path] = recipe.apply(path, desired.get(path, originals.get(path)))
    return originals, desired
