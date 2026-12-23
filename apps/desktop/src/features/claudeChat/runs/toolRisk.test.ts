import { describe, expect, it } from 'vitest';
import { toolRisk } from './toolRisk';

describe('toolRisk', () => {
  it.each([
    ['mcp__files__delete_file', 'delete'],
    ['mcp__files__removeItem', 'delete'],
    ['mcp__pages__publish_page', 'publish'],
    ['mcp__repo__merge_pull_request', 'publish'],
    ['mcp__host__job_signal', 'decides'],
    ['AskUserQuestion', 'decides'],
    ['mcp__files__write_file', 'unsure'],
    ['mcp__mail__send', 'unsure'],
  ])('keeps %s on a line of its own: %s', (tool, risk) => {
    expect(toolRisk(tool)).toBe(risk);
  });

  it.each([
    'mcp__db__query',
    'mcp__host__screenshot',
    'mcp__host__job_read',
    'NotebookRead',
    'Skill',
  ])('lets %s share one with itself', (tool) => {
    expect(toolRisk(tool)).toBeNull();
  });
});
