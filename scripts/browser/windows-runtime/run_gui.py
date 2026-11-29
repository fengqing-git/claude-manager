#!/usr/bin/env python3
"""Run only the new native fixture through a limited interactive-token task."""

import argparse
import uuid

from deploy import HERE, load_run, quote, remote


def run(run_id):
    local, state = load_run(run_id)
    template = (HERE / "gui_commands.txt").read_text()
    if template.count("__ROOT__") != 1 or template.count("__RUN__") != 1:
        raise RuntimeError("GUI command template differs")
    script = template.replace("__ROOT__", quote(state["root"])).replace("__RUN__", quote(run_id))
    remote(script, local / ("gui-output-" + uuid.uuid4().hex + ".json"), timeout=100)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    run(parser.parse_args().run_id)
