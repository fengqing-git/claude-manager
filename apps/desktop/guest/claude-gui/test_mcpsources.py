"""Checks mcpsources.py: where each MCP server of a tab's session is configured, as the plugin is
told with `read_mcp`. Run: python3 -I test_mcpsources.py
"""

import json
import os
import queue
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102

configured_mcp_servers = PROGRAM["configured_mcp_servers"]
launch_configs = PROGRAM["launch_configs"]
launch_of = PROGRAM["launch_of"]
mcp_json = PROGRAM["mcp_json"]
start_mcp_read = PROGRAM["start_mcp_read"]
HELPER = PROGRAM["MCP_HELPER"]


def served(server_id):
    return {"type": "stdio", "command": HELPER, "args": ["connect", server_id]}


class Scratch(unittest.TestCase):
    def setUp(self):
        handle = tempfile.TemporaryDirectory()
        self.addCleanup(handle.cleanup)
        self.root = os.path.realpath(handle.name)
        self.settings = os.path.join(self.root, ".claude.json")
        self.project = os.path.join(self.root, "shop")
        self.cwd = os.path.join(self.project, "web")
        os.makedirs(self.cwd)
        os.mkdir(os.path.join(self.project, ".git"))

    def write(self, path, value):
        with open(path, "w", encoding="utf-8") as file:
            json.dump(value, file)

    def found(self, arguments=()):
        return configured_mcp_servers(self.settings, self.cwd, list(arguments))


class SourcesTest(Scratch):
    def test_each_scope_is_named_and_claude_managers_own_servers_are_told_apart(self):
        self.write(
            self.settings,
            {
                "mcpServers": {
                    "cm-feedback": served("builtin:feedback"),
                    "host": served("builtin:hostctl"),
                    "chrome-devtools": served("user:chrome-devtools"),
                    "notes": {"command": "npx", "args": ["-y", "notes-mcp"], "env": {"TOKEN": "secret"}},
                },
                "projects": {self.project: {"mcpServers": {"db": {"type": "http", "url": "http://x"}}}},
            },
        )
        self.write(os.path.join(self.project, ".mcp.json"), {"mcpServers": {"lint": {"command": "lint"}}})
        crew = json.dumps({"mcpServers": {"crew": served("builtin:crew/lead/oabc12/k0"), "extra": {"command": "x"}}})
        self.assertEqual(
            self.found(["claude", "--mcp-config", crew, "--model", "haiku"]),
            [
                {"name": "db", "source": "local"},
                {"name": "lint", "source": "project"},
                {"name": "cm-feedback", "source": "cm"},
                {"name": "host", "source": "cm"},
                {"name": "chrome-devtools", "source": "host"},
                {"name": "notes", "source": "user"},
                {"name": "crew", "source": "cm"},
                {"name": "extra", "source": "session"},
            ],
        )

    def test_the_nearer_scope_wins_a_name_set_twice(self):
        self.write(
            self.settings,
            {"mcpServers": {"db": {"command": "user"}}, "projects": {self.cwd: {"mcpServers": {"db": {"command": "local"}}}}},
        )
        self.write(os.path.join(self.cwd, ".mcp.json"), {"mcpServers": {"db": {"command": "project"}}})
        self.assertEqual(self.found(), [{"name": "db", "source": "local"}])

    def test_nothing_but_names_and_sources_is_passed_on(self):
        self.write(self.settings, {"mcpServers": {"notes": {"command": "npx", "env": {"TOKEN": "secret-value"}}}})
        text = json.dumps(self.found())
        self.assertNotIn("secret", text)
        self.assertNotIn("npx", text)

    def test_names_the_wire_would_not_take_are_left_out_and_the_list_stops_at_64(self):
        servers = {f"s{index:03}": {"command": "x"} for index in range(80)}
        servers.update({"": {"command": "x"}, "bad\nname": {"command": "x"}, "n" * 201: {"command": "x"}})
        self.write(self.settings, {"mcpServers": servers})
        names = [server["name"] for server in self.found()]
        self.assertEqual(names, [f"s{index:03}" for index in range(64)])

    def test_a_missing_bad_or_oversized_file_names_nothing(self):
        self.assertEqual(self.found(), [])
        with open(self.settings, "w", encoding="utf-8") as file:
            file.write("{not json")
        self.assertEqual(self.found(), [])
        self.write(self.settings, ["not", "an", "object"])
        self.assertEqual(self.found(), [])
        self.write(self.settings, {"mcpServers": ["a"], "projects": []})
        self.assertEqual(self.found(), [])
        big = os.path.join(self.cwd, ".mcp.json")
        with open(big, "w", encoding="utf-8") as file:
            file.write('{"mcpServers": {"big": {}}, "pad": "' + "x" * (1024 * 1024) + '"}')
        self.assertEqual(self.found(), [])
        self.assertIsNone(mcp_json(self.cwd, 1024))

    def test_a_fifo_never_holds_the_read_up(self):
        os.mkfifo(os.path.join(self.cwd, ".mcp.json"))
        self.assertEqual(self.found(), [])


class LaunchTest(Scratch):
    def test_every_spelling_of_the_flag_is_read_and_a_file_is_found_from_the_folder(self):
        self.write(os.path.join(self.cwd, "one.json"), {"mcpServers": {"one": {}}})
        configs = launch_configs(
            ["claude", "--mcp-config=one.json", "--mcp-config", '{"mcpServers": {"two": {}}}', "missing.json", "-p"],
            self.cwd,
        )
        self.assertEqual(configs, [{"mcpServers": {"one": {}}}, {"mcpServers": {"two": {}}}])

    def test_a_command_line_and_folder_are_read_from_proc(self):
        proc = os.path.join(self.root, "proc")
        os.makedirs(os.path.join(proc, "42"))
        with open(os.path.join(proc, "42", "cmdline"), "wb") as file:
            file.write(b"claude\0--mcp-config\0/tmp/x.json\0")
        os.symlink(self.cwd, os.path.join(proc, "42", "cwd"))
        self.assertEqual(launch_of(42, proc), (["claude", "--mcp-config", "/tmp/x.json"], self.cwd))
        self.assertEqual(launch_of(43, proc), ([], None))
        self.assertEqual(launch_of(None, proc), ([], None))


class ReadTest(Scratch):
    def test_the_plugin_is_handed_what_the_configuration_names(self):
        self.write(self.settings, {"mcpServers": {"notes": {"command": "x"}}})
        handed = queue.Queue()

        class Bridge:
            plugin = (None, None)

            def queue_command(self, command):
                handed.put(command)

        doubles = {"claude_settings_path": lambda: self.settings}
        with mock.patch.dict(PROGRAM, doubles), mock.patch("os.getcwd", return_value=self.cwd):
            start_mcp_read(Bridge())
            command = handed.get(timeout=10)
        self.assertEqual(command, {"type": "read_mcp", "configured": [{"name": "notes", "source": "user"}]})


if __name__ == "__main__":
    unittest.main()
