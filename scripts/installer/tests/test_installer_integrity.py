"""Exercise actual installer guards with synthetic bytes. Never contact vendors."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import subprocess
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import init as installer
from app import steps, verified_installer as runner


class InstallerIntegrityTest(unittest.TestCase):
    def test_region_comes_from_desktop_without_a_network_probe(self):
        with mock.patch("urllib.request.urlopen") as fetch:
            for apex, region in (("ofox.io", "CN"), ("ofox.ai", "INTL"), ("", "CN")):
                with mock.patch.dict(os.environ, {"OFOX_INSTALL_APEX": apex}):
                    self.assertEqual(installer.detect_region(), region)
            fetch.assert_not_called()

    def test_all_shell_routes_use_the_pinned_runner(self):
        self.addCleanup(steps.set_region, "CN")
        self.assertEqual(runner.PINS[runner.NVM_URL], runner.PINS[runner.NVM_MIRROR_URL])
        for url, digest in runner.PINS.items():
            self.assertTrue(url.startswith("https://"))
            self.assertRegex(digest, r"^[0-9a-f]{64}$")
        with mock.patch.object(subprocess, "run") as network:
            for region in ("CN", "INTL"):
                steps.set_region(region)
                for step in (steps.NvmStep(), steps.HermesStep(), steps.GrokBuildStep(),
                             steps.MiniMaxCodeStep(), steps.OhMyPiStep()):
                    with self.subTest(region=region, tool=step.name):
                        cmd = step.terminal_command()
                        self.assertNotIn("curl ", cmd + step.failure_hint())
                        self.assertIn("verified_installer.py", cmd)
                        self.assertTrue(any(url in cmd for url in runner.PINS))
            network.assert_not_called()

    def test_unlisted_sources_fail_before_download(self):
        with mock.patch.object(subprocess, "run") as run:
            self.assertEqual(runner.install("https://example.invalid"), runner.INTEGRITY_FAILURE)
            run.assert_not_called()

    def test_rejected_downloads_never_reach_the_shell(self):
        for data, code in ((b"echo changed", 0), (b"", 0), (b"echo partial", 22)):
            with mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess(
                [], code, stdout=data
            )) as run:
                self.assertEqual(runner.install(steps.GrokBuildStep.installer_url),
                                 1 if code else runner.INTEGRITY_FAILURE)
                run.assert_called_once()
                args = run.call_args.args[0]
                self.assertEqual(args[:2], ["/usr/bin/curl", "-q"])
                self.assertEqual(args[args.index("--proto") + 1], "=https")
                self.assertEqual(args[args.index("--proto-redir") + 1], "=https")

    def test_verified_bytes_are_passed_once_and_shell_failures_propagate(self):
        url = steps.OhMyPiStep.installer_url
        data = b"exit 17\n"
        download = subprocess.CompletedProcess([], 0, stdout=data)
        shell = subprocess.CompletedProcess([], 17)
        with mock.patch.dict(runner.PINS, {url: hashlib.sha256(data).hexdigest()}), \
                mock.patch.object(subprocess, "run", side_effect=[download, shell]) as run:
            self.assertEqual(runner.install(url), 17)
            self.assertEqual(run.call_count, 2)
            self.assertEqual(run.call_args.args[0], ["/bin/sh", "-s", "--", "--binary"])
            self.assertEqual(run.call_args.kwargs["input"], data)
