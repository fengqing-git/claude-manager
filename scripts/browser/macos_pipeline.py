"""The complete macOS recipe chain: the product layer, then controlled spawn.

Offline recipe checks use this view; the checkout itself is changed only by
product_patch.py and macos_spawn_patch.py.
"""

import macos_spawn_patch as spawn
import product_layers
import product_patch
from fingerprint import build_edits  # noqa: F401  (re-exported for recipe checks)
from fingerprint.device import patch as device_profile  # noqa: F401
from fingerprint.rendering import patch as rendering_profile  # noqa: F401
from recipe_patch import make_patch, read_text, render  # noqa: F401

MAC = spawn.MAC
SOURCE = spawn.SOURCE
validate = spawn.validate
PRODUCT_ADDITIONS = product_layers.additions()
PRODUCT_RECIPES = product_layers.recipes(product_layers.MACOS)
ADDITIONS = {**PRODUCT_ADDITIONS, **spawn.ADDITIONS}
RECIPES = PRODUCT_RECIPES + spawn.RECIPES


def read_baseline(paths=()):
    """Originals before the product layer, plus spawn-only originals."""
    product_paths = product_layers.paths(product_layers.MACOS)
    originals, _ = product_patch.read_baseline(MAC, product_paths, PRODUCT_ADDITIONS)
    spawn_paths = sorted(set(spawn.ADDITIONS) | {p for r in spawn.RECIPES for p in r.PATHS})
    spawn_originals, _ = spawn.read_baseline(spawn_paths)
    for path, text in spawn_originals.items():
        originals.setdefault(path, text)
    for path in set(paths) - set(originals) - set(ADDITIONS):
        originals[path] = read_text(SOURCE / path)
    return originals, None


def desired(originals):
    product = render(PRODUCT_ADDITIONS, PRODUCT_RECIPES, originals, SOURCE)
    final = render(spawn.ADDITIONS, spawn.RECIPES, {**originals, **product}, SOURCE)
    return {**product, **final}
