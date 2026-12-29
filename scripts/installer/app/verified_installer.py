"""Run a reviewed bootstrap from the exact bytes verified in memory (macOS)."""
from __future__ import annotations

import hashlib
import os
import re
import shlex
import subprocess
import sys
from typing import Optional

# Reserved by the Terminal wrapper to distinguish integrity from vendor errors.
INTEGRITY_FAILURE = 65

NVM_URL = "https://raw.githubusercontent.com/nvm-sh/nvm/v0.40.1/install.sh"
NVM_MIRROR_URL = "https://gitee.com/mirrors/nvm/raw/v0.40.1/install.sh"
HERMES_MIRROR_URL = "https://res1.hermesagent.org.cn/install.sh"
HERMES_OFFICIAL_URL = "https://hermes-agent.nousresearch.com/install.sh"
GROK_URL = "https://x.ai/cli/install.sh"
MCODE_URL = "https://filecdn.minimax.chat/public/install.sh"
OMP_URL = "https://raw.githubusercontent.com/can1357/oh-my-pi/5ce928e04655d6f912bb479c0a612fe44bcd773a/scripts/install.sh"

# Pin the bytes shipped by each upstream. A changed bootstrap needs review
# before the next Desktop release, never a digest supplied by the same request.
NVM_SHA256 = "abdb525ee9f5b48b34d8ed9fc67c6013fb0f659712e401ecd88ab989b3af8f53"
PINS = {
    NVM_URL: NVM_SHA256,
    NVM_MIRROR_URL: NVM_SHA256,
    HERMES_MIRROR_URL: "49615f01e39297034411bfe5084c57710152ba718f95a099d16bc50d110fbc2f",
    HERMES_OFFICIAL_URL: "80750f93ed5cf7a78ebebb58626dae41cc443f75d63feceb2f0051d10d15873e",
    GROK_URL: "ccec6470ae378051141a8f4860b1a9d59c5b2d97950e94307bee1ab6759cd304",
    MCODE_URL: "c48b77b4a777fdac463590119ec7037677bef82f74903e4619cb9d55c096b1d2",
    OMP_URL: "596a28c19ad95d4d52d96e31ccf69681df9b1895ec37d95d78c6076f72beb9c2",
}


def installer_command(url: str) -> str:
    # Terminal runs this from an unrelated cwd and the app path may contain spaces.
    return shlex.join(["/usr/bin/python3", "-I", "-B", os.path.abspath(__file__), url])


def _download(url: str) -> Optional[bytes]:
    try:
        result = subprocess.run(
            ["/usr/bin/curl", "-q", "--proto", "=https", "--proto-redir", "=https",
             "-fsSL", "--max-time", "30", "--max-filesize", "2097152", url],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, timeout=35,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    return result.stdout if result.returncode == 0 else None


def install(url: str) -> int:
    if not url.startswith("https://") or url not in PINS:
        return INTEGRITY_FAILURE
    script = _download(url)
    if script is None and url == HERMES_MIRROR_URL:
        print("镜像不可用，改用官方安装脚本", flush=True)
        url = HERMES_OFFICIAL_URL
        script = _download(url)
    if script is None:
        print("安装脚本下载失败。", file=sys.stderr)
        return 1
    if hashlib.sha256(script).hexdigest() != PINS[url]:
        print("安装脚本校验失败，已停止安装。请检查 Ofox Desktop 是否有更新。", file=sys.stderr)
        return INTEGRITY_FAILURE

    shell = ["/bin/bash", "-s", "--"]
    if url == HERMES_MIRROR_URL:
        # This mirror installs Python 3.11. Use its matching Hermes revision.
        match = re.search(rb'^UPSTREAM_COMMIT="([0-9a-f]{40})"', script, re.M)
        if not match:
            print("镜像安装脚本缺少配套的上游版本，已停止安装。", file=sys.stderr)
            return INTEGRITY_FAILURE
        commit = match.group(1).decode("ascii")
        print(f"锁定上游提交 {commit}（与镜像安装脚本配套）", flush=True)
        shell.extend(["--commit", commit, "--skip-setup"])
    elif url == HERMES_OFFICIAL_URL:
        shell.extend(["--non-interactive", "--skip-setup", "--skip-browser"])
    elif url == OMP_URL:
        shell = ["/bin/sh", "-s", "--", "--binary"]
    code = subprocess.run(shell, input=script).returncode
    return 1 if code == INTEGRITY_FAILURE else code


if __name__ == "__main__":
    sys.exit(install(sys.argv[1]) if len(sys.argv) == 2 else 1)
