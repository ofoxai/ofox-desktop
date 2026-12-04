"""Verify opt-in CLI installers and their local availability checks."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from app import steps  # noqa: E402


class ExtraToolInstallersTest(unittest.TestCase):
    def test_all_five_tools_have_official_install_routes(self):
        for name, source in {
            "grok": "https://x.ai/cli/install.sh",
            "mcode": "https://filecdn.minimax.chat/public/install.sh",
            "kimi": "@moonshot-ai/kimi-code",
            "omp": "https://omp.sh/install",
            "copilot": "@github/copilot",
        }.items():
            with self.subTest(tool=name):
                step = steps.get_tool_step(name)
                self.assertIsNotNone(step)
                self.assertIn(source, step.terminal_command())

    def test_omp_in_default_install_path_works_without_a_shell_path_edit(self):
        with tempfile.TemporaryDirectory() as home:
            binary = Path(home) / ".local/bin/omp"
            binary.parent.mkdir(parents=True)
            binary.write_text("#!/bin/sh\nprintf '1.2.3\\n'\n", encoding="utf-8")
            binary.chmod(0o700)
            with mock.patch.dict(os.environ, {"HOME": home}), mock.patch.object(
                steps, "login_shell_path", return_value="/usr/bin:/bin"
            ):
                self.assertTrue(steps.get_tool_step("omp").verify())
                binary.write_text("#!/bin/sh\nexit 1\n", encoding="utf-8")
                self.assertFalse(steps.get_tool_step("omp").verify())

    def test_clt_wait_ends_after_a_cancelled_or_stalled_install(self):
        script = Path(steps.__file__).resolve().parents[1] / "init.sh"
        fixture = """
uname() { printf 'arm64\n'; }
xcode-select() { test "$1" = "--install"; }
sleep() { :; }
source "$0" "$@"
"""
        result = subprocess.run(
            ["/bin/bash", "-c", fixture, str(script), "--tool", "omp"],
            env={"PATH": "/usr/bin:/bin"},
            capture_output=True,
            timeout=6,
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn(b"CLT_INSTALL_TIMEOUT", result.stdout)

    def test_grok_keeps_the_vendor_from_replacing_existing_path_aliases(self):
        with tempfile.TemporaryDirectory() as home:
            fake_bin = Path(home) / "bin"
            fake_bin.mkdir()
            curl = fake_bin / "curl"
            curl.write_text(
                "#!/bin/sh\n"
                "printf '%s\\n' 'case \":$PATH:\" in *\":$HOME/.grok/bin:\"*) exit 0;; *) exit 1;; esac'\n",
                encoding="utf-8",
            )
            curl.chmod(0o700)
            result = subprocess.run(
                ["/bin/bash", "-c", steps.get_tool_step("grok").terminal_command()],
                env={"HOME": home, "PATH": f"{fake_bin}:/usr/bin:/bin"},
                capture_output=True,
                timeout=5,
            )
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_mcode_installer_uses_active_sdk_if_no_override_is_set(self):
        with tempfile.TemporaryDirectory() as home:
            active_sdk = Path(home) / "Active Xcode SDK"
            active_sdk.mkdir()
            override_sdk = Path(home) / "Explicit SDK"
            override_sdk.mkdir()
            fixture = """
xcrun() {
    test "$*" = "--sdk macosx --show-sdk-path" && test -n "$FIXTURE_SDK" || return 1
    printf '%s\n' "$FIXTURE_SDK"
}
curl() { printf '%s\n' 'printf "vendor SDKROOT=<%s>\\n" "${SDKROOT:-}"'; }
"""
            command = fixture + steps.get_tool_step("mcode").terminal_command()
            for existing, selected, expected in (
                (None, str(active_sdk), str(active_sdk)),
                (str(override_sdk), str(active_sdk), str(override_sdk)),
                (None, "", ""),
                (None, str(Path(home) / "Missing.sdk"), ""),
            ):
                with self.subTest(existing=existing, selected=selected):
                    env = {"HOME": home, "PATH": "/usr/bin:/bin", "FIXTURE_SDK": selected}
                    if existing is not None:
                        env["SDKROOT"] = existing
                    result = subprocess.run(
                        ["/bin/bash", "-e", "-c", command],
                        env=env,
                        capture_output=True,
                        text=True,
                        timeout=5,
                    )
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertIn(f"vendor SDKROOT=<{expected}>", result.stdout)
