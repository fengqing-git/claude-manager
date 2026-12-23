import { describe, expect, it } from 'vitest';
import { aboutOf } from './scriptWords';

describe('aboutOf', () => {
  it.each([
    ['# Count the lines\nimport os\nprint(1)', 'Count the lines'],
    [
      '#!/usr/bin/env python3\n# -*- coding: utf-8 -*-\n"""List the names.\n\nUsage: x\n"""',
      'List the names',
    ],
    [
      'import json\nfrom a import (\n  b,\n)\n\n# Read it and\n# print it. Then stop.\nx = 1',
      'Read it and…',
    ],
    ["const fs = require('fs');\n// Try (all) of them\nrun()", 'Try (all) of them'],
    ["import { a } from 'b';\n/**\n * Try it out.\n *\n * @param x\n */\nrun()", 'Try it out'],
    ['/* eslint-disable */\n// @ts-nocheck\n/* Draw it */\nx()', 'Draw it'],
    ['# ---- Set it up ----\nx = 1', 'Set it up'],
    [
      '# SPDX-License-Identifier: MIT\n# Copyright 2026 Example\n# Counts the names',
      'Counts the names',
    ],
    ['# Look for e.g. the first one. More', 'Look for e.g. the first one'],
    ['# 先讀記錄，再數一數。然後寫回去\nimport x', '先讀記錄，再數一數'],
    ['# Is it still there? If not, stop.', 'Is it still there?'],
    ['set -euo pipefail\ncd /w\n# Build all:\npnpm build', 'Build all'],
  ])('is the first sentence %j says of itself', (script, words) => {
    expect(aboutOf(script)).toBe(words);
  });

  it.each([
    'import json\nprint(1)\n# Too late: only of what follows',
    '# type: ignore\nimport x\nprint(1)',
    // A command or a line of code put out of use is no word about the script.
    '# git push origin main\npnpm build',
    '# rm -rf dist\nls',
    '# ./deploy.sh\nls',
    '# Rscript a.R\nls',
    '# Remove-Item x\nls',
    '# DROP TABLE a;\nx',
    '# Client(a).run()\nx = 1',
    '# print(x)\n# x = 1\nprint(2)',
    // Nor is what stands below it: what the first one is, is not known.
    "# os.remove('a')\n# Count the lines\nprint(1)",
    '# count the lines\nprint(1)',
    '# Setup\nx = 1',
    '# ------\nx = 1',
    'print(1)',
    '',
  ])('is nothing for %j', (script) => {
    expect(aboutOf(script)).toBe('');
  });

  it('cuts a very long one, and is not held up by one written to do so', () => {
    expect(aboutOf(`# Word ${'word '.repeat(200)}`)).toMatch(/^Word .*word…$/);
    for (const sign of ['=', ' ', 'a. ', '#', '(', '/*']) {
      expect(aboutOf(`import x ${sign.repeat(200_000)}x)`)).toBe('');
      expect(aboutOf(`# aa${sign.repeat(200_000)}x`).length).toBeLessThan(200);
    }
  });
});
