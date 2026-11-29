"""Compose recorded pristine recipes only into a private VFS overlay."""
from functools import lru_cache
from pathlib import Path
import sys
from . import patch
ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "scripts/browser"))

@lru_cache(maxsize=1)
def recorded_overlay():
    import macos_pipeline as integration
    recipes = integration.RECIPES
    paths = sorted(set(integration.ADDITIONS) | {p for r in recipes for p in r.PATHS} | set(patch.PATHS))
    originals, state = integration.read_baseline(paths)
    desired = dict(integration.ADDITIONS)
    desired.update({p: f.read_text() for p, f in patch.ADDITIONS.items()})
    for recipe in recipes:
        for path in recipe.PATHS:
            desired[path] = recipe.apply(path, desired.get(path, originals.get(path)))
    if patch not in recipes:
        for path in patch.PATHS:
            desired[path] = patch.apply(path, desired.get(path, originals.get(path)))
    return originals, desired
