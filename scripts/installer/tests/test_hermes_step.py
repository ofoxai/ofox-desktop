"""Hermes 安装：装完必须真正能启动；国内走镜像并锁定配套 commit，海外走官方脚本。"""
from __future__ import annotations

import hashlib
import os
import subprocess
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from app import verified_installer as runner
from app import steps as steps_mod  # noqa: E402
from app.steps import (  # noqa: E402
    HERMES_MIRROR_URL,
    HERMES_OFFICIAL_URL,
    HermesStep,
    set_region,
)

MIRROR_SCRIPT = (
    '#!/usr/bin/env bash\n'
    'MIRROR_VERSION="2026.07.11-59c36de"\n'
    'UPSTREAM_COMMIT="3b2ef789dfcf92f5b7b18c08c59d25948e50857f"\n'
    'PYTHON_VERSION="3.11"\n'
)
HERMES_PATH = os.path.expanduser("~/.local/bin/hermes")


def _completed(code: int, stderr: str = "", stdout="") -> subprocess.CompletedProcess:
    return subprocess.CompletedProcess(args=[], returncode=code, stdout=stdout, stderr=stderr)


def _only_local_bin_exists(path: str) -> bool:
    return path == HERMES_PATH


class HermesInstallCommandTest(unittest.TestCase):
    def tearDown(self):
        set_region("CN")

    def test_region_selects_the_expected_bootstrap(self):
        set_region("INTL")
        step = HermesStep()
        self.assertIn(HERMES_OFFICIAL_URL, step.terminal_command())
        set_region("CN")
        self.assertIn(HERMES_MIRROR_URL, step.terminal_command())

    def test_cn_reads_the_upstream_commit_from_the_verified_bytes_once(self):
        script = MIRROR_SCRIPT.encode()
        with (
            mock.patch.dict(runner.PINS, {HERMES_MIRROR_URL: hashlib.sha256(script).hexdigest()}),
            mock.patch.object(runner, "_download", return_value=script) as fetch,
            mock.patch.object(subprocess, "run", return_value=_completed(0)) as run,
        ):
            self.assertEqual(runner.install(HERMES_MIRROR_URL), 0)
        fetch.assert_called_once_with(HERMES_MIRROR_URL)
        run.assert_called_once_with(
            ["/bin/bash", "-s", "--", "--commit",
             "3b2ef789dfcf92f5b7b18c08c59d25948e50857f", "--skip-setup"],
            input=script,
        )

    def test_cn_rejects_missing_commit_or_changed_mirror_without_retry(self):
        for script, expected in (
            (b"#!/bin/bash", b"#!/bin/bash"),
            (b'UPSTREAM_COMMIT="invalid"', b'UPSTREAM_COMMIT="invalid"'),
            (MIRROR_SCRIPT.encode(), b"changed"),
        ):
            with (
                mock.patch.dict(runner.PINS, {HERMES_MIRROR_URL: hashlib.sha256(expected).hexdigest()}),
                mock.patch.object(runner, "_download", return_value=script) as fetch,
                mock.patch.object(subprocess, "run") as run,
            ):
                self.assertNotEqual(runner.install(HERMES_MIRROR_URL), 0)
            fetch.assert_called_once_with(HERMES_MIRROR_URL)
            run.assert_not_called()

    def test_mirror_network_failure_uses_the_official_pin_and_options(self):
        official = b"exit 0"
        for data, expected in ((official, 0), (b"different", runner.INTEGRITY_FAILURE)):
            with (
                mock.patch.dict(runner.PINS, {HERMES_OFFICIAL_URL: hashlib.sha256(official).hexdigest()}),
                mock.patch.object(runner, "_download", side_effect=[None, data]) as fetch,
                mock.patch.object(subprocess, "run", return_value=_completed(0)) as run,
            ):
                self.assertEqual(runner.install(HERMES_MIRROR_URL), expected)
            self.assertEqual(fetch.call_args_list, [
                mock.call(HERMES_MIRROR_URL), mock.call(HERMES_OFFICIAL_URL),
            ])
            if expected == 0:
                run.assert_called_once_with(
                    ["/bin/bash", "-s", "--", "--non-interactive", "--skip-setup", "--skip-browser"],
                    input=official,
                )
            else:
                run.assert_not_called()


class HermesVerifyTest(unittest.TestCase):
    def setUp(self):
        # 不真的起登录 shell 去取 PATH。
        patcher = mock.patch.object(steps_mod, "login_shell_env", return_value={})
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_search_paths_include_the_mirror_wrapper_location(self):
        self.assertIn("~/.local/bin/hermes", HermesStep.bin_search_paths)

    def test_verify_runs_the_installed_binary(self):
        step = HermesStep()
        with (
            mock.patch.object(os.path, "isfile", side_effect=_only_local_bin_exists),
            mock.patch.object(steps_mod.subprocess, "run", return_value=_completed(0)) as run,
        ):
            self.assertTrue(step.verify())
        self.assertEqual(run.call_count, 2)
        self.assertEqual(run.call_args_list[0].args[0], [HERMES_PATH, "--version"])
        self.assertEqual(run.call_args_list[1].args[0], [HERMES_PATH, "--help"])
        self.assertEqual(run.call_args_list[0].kwargs["timeout"], 60)
        self.assertNotIn("curl", step.failure_hint())

    def test_failure_hint_carries_the_last_stderr_line_on_one_line(self):
        step = HermesStep()
        stderr = (
            "Traceback (most recent call last):\n"
            '  File "hermes_yaml.py", line 10, in <module>\n'
            "ModuleNotFoundError: No module named 'ruamel'\n"
        )
        with (
            mock.patch.object(os.path, "isfile", side_effect=_only_local_bin_exists),
            mock.patch.object(steps_mod.subprocess, "run", return_value=_completed(1, stderr=stderr)),
        ):
            self.assertFalse(step.verify())
        hint = step.failure_hint()
        self.assertIn("Hermes 已安装但无法启动: ModuleNotFoundError: No module named 'ruamel'", hint)
        self.assertNotIn("\n", hint)

    def test_timeout_and_missing_binary_are_reported(self):
        step = HermesStep()
        with (
            mock.patch.object(os.path, "isfile", side_effect=_only_local_bin_exists),
            mock.patch.object(
                steps_mod.subprocess,
                "run",
                side_effect=subprocess.TimeoutExpired(cmd="hermes", timeout=60),
            ),
        ):
            self.assertFalse(step.verify())
        self.assertIn("hermes --version 超时（60s）", step.failure_hint())

        with (
            mock.patch.object(os.path, "isfile", return_value=False),
            mock.patch.object(steps_mod.shutil, "which", return_value=None),
        ):
            self.assertFalse(step.verify())
        self.assertIn("未找到 hermes 可执行文件", step.failure_hint())

    def test_a_crashing_binary_counts_as_not_installed(self):
        step = HermesStep()
        with (
            mock.patch.object(os.path, "isfile", side_effect=_only_local_bin_exists),
            mock.patch.object(steps_mod.subprocess, "run", return_value=_completed(1, stderr="boom")),
        ):
            self.assertFalse(step.check())
        with (
            mock.patch.object(os.path, "isfile", side_effect=_only_local_bin_exists),
            mock.patch.object(steps_mod.subprocess, "run", return_value=_completed(0)),
        ):
            self.assertTrue(step.check())


if __name__ == "__main__":
    unittest.main()
