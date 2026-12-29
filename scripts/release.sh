#!/usr/bin/env bash
#
# Build and notarize a local macOS installer. Publish via the GitHub Actions
# Release workflow, which verifies both platform artifacts and signs the update
# manifest. This helper does not write to R2.
#
# Usage:
#   scripts/release.sh
#   scripts/release.sh --skip-build
#   scripts/release.sh --dry-run
#
set -euo pipefail

# ── 代码签名 / 公证 ───────────────────────────────────────────────────
# 全部凭据从环境变量读，不在仓库里硬编码任何身份信息。
# 未设置时自动从钥匙串解析唯一的 Developer ID Application 身份。
if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  APPLE_SIGNING_IDENTITY=$(security find-identity -v -p codesigning \
    | grep "Developer ID Application" | grep -oE '"[^"]+"' | head -1 | tr -d '"')
  [[ -z "$APPLE_SIGNING_IDENTITY" ]] && {
    echo "❌ 钥匙串里找不到 Developer ID Application 身份，也未设置 APPLE_SIGNING_IDENTITY" >&2
    exit 1
  }
fi
# 公证用 app-specific password：兼容本机历史变量名 APPLE_APP_SPECIFIC_PASSWORD。
# Tauri 期望 APPLE_PASSWORD；我们把它对齐过去。
APPLE_PASSWORD="${APPLE_PASSWORD:-${APPLE_APP_SPECIFIC_PASSWORD:-}}"
export APPLE_SIGNING_IDENTITY
export APPLE_PASSWORD
# APPLE_ID / APPLE_TEAM_ID 需已在环境变量里（公证时校验，缺了会报错）。

# ── 解析参数 ───────────────────────────────────────────────────────────
SKIP_BUILD=0
DRY_RUN=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --dry-run)    DRY_RUN=1; shift ;;
    *) echo "未知参数: $1" >&2; exit 1 ;;
  esac
done

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

# ── 1. 校验版本号三处一致 ─────────────────────────────────────────────
VER_PKG=$(node -p "require('./package.json').version")
VER_TAURI=$(node -p "require('./src-tauri/tauri.conf.json').version")
VER_CARGO=$(grep -m1 '^version = ' src-tauri/Cargo.toml | sed -E 's/version = "(.*)"/\1/')

if [[ "$VER_PKG" != "$VER_TAURI" || "$VER_PKG" != "$VER_CARGO" ]]; then
  echo "❌ 版本号不一致：" >&2
  echo "   package.json   = $VER_PKG" >&2
  echo "   tauri.conf.json= $VER_TAURI" >&2
  echo "   Cargo.toml     = $VER_CARGO" >&2
  echo "请先统一三处版本号再发布。" >&2
  exit 1
fi
VERSION="$VER_PKG"
echo "▶ 发布版本: v$VERSION"

# ── 2. 打包（本机 host 即 aarch64-apple-darwin，不带 --target）─────────
# Tauri 在 build 期间会用上面 export 的 APPLE_SIGNING_IDENTITY 签名，并用
# APPLE_ID/APPLE_PASSWORD/APPLE_TEAM_ID 公证 + staple 内含的 .app。
# 注意：Tauri **不会**对 dmg 容器本身 staple，见第 3.5 步。
if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "▶ 打包 (pnpm tauri build，含签名+公证 .app) ..."
  if [[ "$DRY_RUN" -eq 0 ]]; then
    pnpm tauri build -- --locked
  else
    echo "  [dry-run] 跳过实际 build"
  fi
else
  echo "▶ --skip-build：复用已有产物"
fi

# ── 3. 定位 dmg ───────────────────────────────────────────────────────
# tauri 产物：src-tauri/target/release/bundle/dmg/Ofox Desktop_<ver>_aarch64.dmg
DMG_SRC=$(find src-tauri/target -path "*/release/bundle/dmg/*.dmg" -name "*${VERSION}*" 2>/dev/null | head -1)
if [[ -z "$DMG_SRC" && "$DRY_RUN" -eq 0 ]]; then
  echo "❌ 找不到 v$VERSION 的 .dmg 产物。先 build 或检查 target 目录。" >&2
  exit 1
fi
echo "▶ dmg 源文件: ${DMG_SRC:-(dry-run, 未定位)}"

# ── 3.5 公证 + staple dmg 容器 ────────────────────────────────────────
# 关键坑：Tauri 只公证并 staple 了 dmg **内含的 .app**，但 dmg 文件本身没有
# staple——用户下载 dmg 双击挂载时 Gatekeeper 仍判 Unnotarized。这里对 dmg
# 容器单独走 notarytool 公证 + stapler staple。dmg 内 app 已公证，这步很快。
# 用 stapler validate 判断是否已 staple，幂等：重跑 release 不会重复公证。
if [[ "$DRY_RUN" -eq 0 ]]; then
  if xcrun stapler validate "$DMG_SRC" >/dev/null 2>&1; then
    echo "▶ dmg 已 staple，跳过公证"
  else
    : "${APPLE_ID:?APPLE_ID 未设置（公证需要）}"
    : "${APPLE_TEAM_ID:?APPLE_TEAM_ID 未设置（公证需要）}"
    : "${APPLE_PASSWORD:?APPLE_PASSWORD/APPLE_APP_SPECIFIC_PASSWORD 未设置（公证需要）}"
    echo "▶ 公证 dmg 容器 (notarytool submit --wait) ..."
    xcrun notarytool submit "$DMG_SRC" \
      --apple-id "$APPLE_ID" \
      --password "$APPLE_PASSWORD" \
      --team-id "$APPLE_TEAM_ID" \
      --wait
    echo "▶ staple 票据到 dmg ..."
    xcrun stapler staple "$DMG_SRC"
  fi
  echo "▶ 验证 Gatekeeper ..."
  spctl -a -vvv -t open --context context:primary-signature "$DMG_SRC" 2>&1 | sed 's/^/    /'
fi

echo "Local macOS package v$VERSION. Use the Release workflow for publishing."
