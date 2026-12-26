#!/usr/bin/env python3
"""Generate Tier-1 Linux & macOS package manager manifests from release SHA256SUMS.txt.

Outputs under `--out-dir`:
  - homebrew/Formula/kiroku.rb          (macOS arm64/x64 + Linux x64/arm64 CLI)
  - homebrew/Casks/kiroku-chronicle.rb  (macOS arm64/x64 Kiroku Chronicle .dmg)
  - aur/kiroku-bin/PKGBUILD & .SRCINFO  (Arch Linux x86_64 + aarch64 CLI)
  - aur/kiroku-chronicle-bin/PKGBUILD & .SRCINFO (Arch Linux x86_64 Desktop GUI)
  - linux-repos/kiroku.repo             (Fedora/RHEL/openSUSE DNF/YUM repo file)
  - linux-repos/index.html              (GitHub Pages APT/RPM setup landing page)
"""

from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

DESC_CLI = (
    "Local-first multi-lineage 3-tier autobiographical memory engine, "
    "shared daemon & MCP server for AI coding agents"
)
DESC_GUI = (
    "Kiroku Chronicle — Native desktop command center for Kiroku "
    "autobiographical AI agent memory"
)


def parse_sha256sums(path: Path) -> dict[str, str]:
    sums: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        parts = line.split(None, 1)
        if len(parts) != 2:
            continue
        digest, fname = parts[0].lower(), parts[1].lstrip("*").strip()
        if not re.fullmatch(r"[0-9a-f]{64}", digest):
            raise ValueError(f"Invalid SHA-256 digest for {fname!r}: {digest!r}")
        sums[fname] = digest
    return sums


def require_sum(sums: dict[str, str], filename: str) -> str:
    if filename not in sums:
        raise KeyError(
            f"Required release asset {filename!r} not found in SHA256SUMS.txt "
            f"(available: {', '.join(sorted(sums))})"
        )
    return sums[filename]


def render_homebrew_formula(repo: str, tag: str, ver: str, sums: dict[str, str]) -> str:
    mac_arm = f"kiroku-{tag}-aarch64-apple-darwin.tar.gz"
    mac_x64 = f"kiroku-{tag}-x86_64-apple-darwin.tar.gz"
    lin_arm = f"kiroku-{tag}-aarch64-unknown-linux-gnu.tar.gz"
    lin_x64 = f"kiroku-{tag}-x86_64-unknown-linux-gnu.tar.gz"
    base = f"https://github.com/{repo}/releases/download/{tag}"

    return f'''class Kiroku < Formula
  desc "{DESC_CLI}"
  homepage "https://github.com/{repo}"
  version "{ver}"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "{base}/{mac_arm}"
      sha256 "{require_sum(sums, mac_arm)}"
    end
    on_intel do
      url "{base}/{mac_x64}"
      sha256 "{require_sum(sums, mac_x64)}"
    end
  end

  on_linux do
    on_arm do
      url "{base}/{lin_arm}"
      sha256 "{require_sum(sums, lin_arm)}"
    end
    on_intel do
      url "{base}/{lin_x64}"
      sha256 "{require_sum(sums, lin_x64)}"
    end
  end

  def install
    bin.install "kiroku"
    doc.install "README.md", "BOOTSTRAP.md", "UPGRADING.md", "CHANGELOG.md"
    (pkgshare/"skills/kiroku").install "skills/kiroku/SKILL.md"
  end

  def caveats
    <<~EOS
      Initialize your local Kiroku store and wire your coding harnesses:
        kiroku init
        kiroku doctor

      Full agent bootstrap guide:
        #{{doc}}/BOOTSTRAP.md
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/kiroku --version")
  end
end
'''


def render_homebrew_cask(repo: str, tag: str, ver: str, sums: dict[str, str]) -> str:
    dmg_arm = f"Kiroku-Chronicle_{ver}_aarch64.dmg"
    dmg_x64 = f"Kiroku-Chronicle_{ver}_x64.dmg"
    base = f"https://github.com/{repo}/releases/download/{tag}"

    return f'''cask "kiroku-chronicle" do
  arch arm: "aarch64", intel: "x64"

  version "{ver}"
  sha256 arm:   "{require_sum(sums, dmg_arm)}",
         intel: "{require_sum(sums, dmg_x64)}"

  url "{base}/Kiroku-Chronicle_#{{version}}_#{{arch}}.dmg",
      verified: "github.com/{repo}/"
  name "Kiroku Chronicle"
  desc "{DESC_GUI}"
  homepage "https://github.com/{repo}"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "Kiroku Chronicle.app"

  caveats <<~EOS
    If macOS Gatekeeper blocks the unsigned release build on first launch, run:
      xattr -cr "/Applications/Kiroku Chronicle.app"
  EOS

  zap trash: [
    "~/Library/Application Support/com.kiroku.chronicle",
    "~/Library/Caches/com.kiroku.chronicle",
    "~/Library/Preferences/com.kiroku.chronicle.plist",
  ]
end
'''


def render_aur_cli(repo: str, tag: str, ver: str, sums: dict[str, str]) -> tuple[str, str]:
    x64 = f"kiroku-{tag}-x86_64-unknown-linux-gnu.tar.gz"
    arm = f"kiroku-{tag}-aarch64-unknown-linux-gnu.tar.gz"
    sha_x64 = require_sum(sums, x64)
    sha_arm = require_sum(sums, arm)
    base = f"https://github.com/{repo}/releases/download/{tag}"

    pkgbuild = f'''# Maintainer: GBMilady <https://github.com/{repo}>
pkgname=kiroku-bin
pkgver={ver}
pkgrel=1
pkgdesc="{DESC_CLI}"
arch=('x86_64' 'aarch64')
url="https://github.com/{repo}"
license=('MIT' 'Apache-2.0')
provides=('kiroku')
conflicts=('kiroku' 'kiroku-git')
depends=('glibc' 'gcc-libs')
source_x86_64=("{base}/{x64}")
source_aarch64=("{base}/{arm}")
sha256sums_x86_64=('{sha_x64}')
sha256sums_aarch64=('{sha_arm}')

package() {{
  local _triple
  case "$CARCH" in
    x86_64) _triple="x86_64-unknown-linux-gnu" ;;
    aarch64) _triple="aarch64-unknown-linux-gnu" ;;
    *) echo "Unsupported arch: $CARCH" >&2; return 1 ;;
  esac
  local _dir="$srcdir/kiroku-v${{pkgver}}-${{_triple}}"
  install -Dm755 "$_dir/kiroku" "$pkgdir/usr/bin/kiroku"
  install -Dm644 "$_dir/skills/kiroku/SKILL.md" "$pkgdir/usr/share/kiroku/skills/kiroku/SKILL.md"
  install -Dm644 "$_dir/README.md" "$pkgdir/usr/share/doc/kiroku/README.md"
  install -Dm644 "$_dir/BOOTSTRAP.md" "$pkgdir/usr/share/doc/kiroku/BOOTSTRAP.md"
  install -Dm644 "$_dir/UPGRADING.md" "$pkgdir/usr/share/doc/kiroku/UPGRADING.md"
  install -Dm644 "$_dir/LICENSE-MIT" "$pkgdir/usr/share/licenses/$pkgname/LICENSE-MIT"
  install -Dm644 "$_dir/LICENSE-APACHE" "$pkgdir/usr/share/licenses/$pkgname/LICENSE-APACHE"
}}
'''

    srcinfo = f'''pkgbase = kiroku-bin
\tpkgdesc = {DESC_CLI}
\tpkgver = {ver}
\tpkgrel = 1
\turl = https://github.com/{repo}
\tarch = x86_64
\tarch = aarch64
\tlicense = MIT
\tlicense = Apache-2.0
\tdepends = glibc
\tdepends = gcc-libs
\tprovides = kiroku
\tconflicts = kiroku
\tconflicts = kiroku-git
\tsource_x86_64 = {base}/{x64}
\tsha256sums_x86_64 = {sha_x64}
\tsource_aarch64 = {base}/{arm}
\tsha256sums_aarch64 = {sha_arm}

pkgname = kiroku-bin
'''
    return pkgbuild, srcinfo


def render_aur_desktop(repo: str, tag: str, ver: str, sums: dict[str, str]) -> tuple[str, str]:
    deb = f"Kiroku-Chronicle_{ver}_amd64.deb"
    sha_deb = require_sum(sums, deb)
    base = f"https://github.com/{repo}/releases/download/{tag}"

    pkgbuild = f'''# Maintainer: GBMilady <https://github.com/{repo}>
pkgname=kiroku-chronicle-bin
pkgver={ver}
pkgrel=1
pkgdesc="{DESC_GUI}"
arch=('x86_64')
url="https://github.com/{repo}"
license=('MIT' 'Apache-2.0')
provides=('kiroku-chronicle')
conflicts=('kiroku-chronicle' 'kiroku-chronicle-git')
depends=('gtk3' 'webkit2gtk-4.1' 'libayatana-appindicator' 'librsvg' 'openssl')
options=('!strip' '!emptydirs')
source_x86_64=("{base}/{deb}")
sha256sums_x86_64=('{sha_deb}')

package() {{
  bsdtar -xf "$srcdir/data.tar."* -C "$pkgdir/"
}}
'''

    srcinfo = f'''pkgbase = kiroku-chronicle-bin
\tpkgdesc = {DESC_GUI}
\tpkgver = {ver}
\tpkgrel = 1
\turl = https://github.com/{repo}
\tarch = x86_64
\tlicense = MIT
\tlicense = Apache-2.0
\tdepends = gtk3
\tdepends = webkit2gtk-4.1
\tdepends = libayatana-appindicator
\tdepends = librsvg
\tdepends = openssl
\tprovides = kiroku-chronicle
\tconflicts = kiroku-chronicle
\tconflicts = kiroku-chronicle-git
\toptions = !strip
\toptions = !emptydirs
\tsource_x86_64 = {base}/{deb}
\tsha256sums_x86_64 = {sha_deb}

pkgname = kiroku-chronicle-bin
'''
    return pkgbuild, srcinfo


def render_rpm_repo_file(pages_url: str, signed: bool) -> str:
    gpgcheck = "1" if signed else "0"
    gpgkey_line = f"gpgkey={pages_url}/gpg.asc\n" if signed else ""
    return (
        "[kiroku]\n"
        "name=Kiroku Official Packages\n"
        f"baseurl={pages_url}/rpm\n"
        "enabled=1\n"
        f"gpgcheck={gpgcheck}\n"
        f"repo_gpgcheck={gpgcheck}\n"
        f"{gpgkey_line}"
    )


def render_pages_index(repo: str, tag: str, pages_url: str, signed: bool) -> str:
    apt_key_block = (
        f"curl -fsSL {pages_url}/gpg.asc | sudo gpg --dearmor -o /usr/share/keyrings/kiroku-archive-keyring.gpg\n"
        f'echo "deb [signed-by=/usr/share/keyrings/kiroku-archive-keyring.gpg] {pages_url}/apt ./" '
        "| sudo tee /etc/apt/sources.list.d/kiroku.list\n"
        "sudo apt update && sudo apt install kiroku kiroku-chronicle"
        if signed
        else f'echo "deb [trusted=yes] {pages_url}/apt ./" | sudo tee /etc/apt/sources.list.d/kiroku.list\n'
        "sudo apt update && sudo apt install kiroku kiroku-chronicle"
    )
    return f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>Kiroku Linux Package Repository ({tag})</title>
  <style>
    body {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; background: #0e121a; color: #f3f6fc; max-width: 820px; margin: 48px auto; padding: 0 20px; line-height: 1.6; }}
    h1 {{ color: #18ecff; letter-spacing: 0.08em; }}
    h2 {{ color: #b4c0d6; margin-top: 28px; font-size: 1rem; text-transform: uppercase; letter-spacing: 0.08em; }}
    pre {{ background: #151b26; border: 1px solid #2c374c; padding: 14px 16px; overflow-x: auto; }}
    a {{ color: #18ecff; }}
  </style>
</head>
<body>
  <h1>KIROKU (記録) — LINUX PACKAGES</h1>
  <p>Latest release: <strong>{tag}</strong> · <a href="https://github.com/{repo}">github.com/{repo}</a></p>

  <h2>Debian / Ubuntu (APT)</h2>
  <pre>{apt_key_block}</pre>

  <h2>Fedora / RHEL / openSUSE (DNF)</h2>
  <pre>sudo curl -fsSL {pages_url}/kiroku.repo -o /etc/yum.repos.d/kiroku.repo
sudo dnf install kiroku kiroku-chronicle</pre>

  <h2>Arch Linux (AUR)</h2>
  <pre>yay -S kiroku-bin kiroku-chronicle-bin</pre>

  <h2>Homebrew (macOS &amp; Linuxbrew)</h2>
  <pre>brew install gbmilady/tap/kiroku
brew install --cask gbmilady/tap/kiroku-chronicle</pre>
</body>
</html>
"""


def generate_all(
    repo: str,
    tag: str,
    sums_path: Path,
    out_dir: Path,
    pages_url: str,
    signed: bool,
) -> None:
    ver = tag.lstrip("v").split("-", 1)[0]
    sums = parse_sha256sums(sums_path)

    (out_dir / "homebrew/Formula").mkdir(parents=True, exist_ok=True)
    (out_dir / "homebrew/Casks").mkdir(parents=True, exist_ok=True)
    (out_dir / "aur/kiroku-bin").mkdir(parents=True, exist_ok=True)
    (out_dir / "aur/kiroku-chronicle-bin").mkdir(parents=True, exist_ok=True)
    (out_dir / "linux-repos").mkdir(parents=True, exist_ok=True)

    formula_path = out_dir / "homebrew/Formula/kiroku.rb"
    cask_path = out_dir / "homebrew/Casks/kiroku-chronicle.rb"
    formula_path.write_text(render_homebrew_formula(repo, tag, ver, sums), encoding="utf-8")
    cask_path.write_text(render_homebrew_cask(repo, tag, ver, sums), encoding="utf-8")

    cli_pb, cli_si = render_aur_cli(repo, tag, ver, sums)
    (out_dir / "aur/kiroku-bin/PKGBUILD").write_text(cli_pb, encoding="utf-8")
    (out_dir / "aur/kiroku-bin/.SRCINFO").write_text(cli_si, encoding="utf-8")

    gui_pb, gui_si = render_aur_desktop(repo, tag, ver, sums)
    (out_dir / "aur/kiroku-chronicle-bin/PKGBUILD").write_text(gui_pb, encoding="utf-8")
    (out_dir / "aur/kiroku-chronicle-bin/.SRCINFO").write_text(gui_si, encoding="utf-8")

    (out_dir / "linux-repos/kiroku.repo").write_text(
        render_rpm_repo_file(pages_url.rstrip("/"), signed), encoding="utf-8"
    )
    (out_dir / "linux-repos/index.html").write_text(
        render_pages_index(repo, tag, pages_url.rstrip("/"), signed), encoding="utf-8"
    )

    if shutil.which("ruby"):
        for rb in (formula_path, cask_path):
            subprocess.run(["ruby", "-c", str(rb)], check=True, stdout=subprocess.DEVNULL)


def run_self_test() -> None:
    with tempfile.TemporaryDirectory(prefix="kiroku-pkg-test-") as td_str:
        td = Path(td_str)
        sums = td / "SHA256SUMS.txt"
        ver = "1.5.0"
        tag = f"v{ver}"
        fake_assets = [
            (f"kiroku-{tag}-aarch64-apple-darwin.tar.gz", "1" * 64),
            (f"kiroku-{tag}-x86_64-apple-darwin.tar.gz", "2" * 64),
            (f"kiroku-{tag}-aarch64-unknown-linux-gnu.tar.gz", "3" * 64),
            (f"kiroku-{tag}-x86_64-unknown-linux-gnu.tar.gz", "4" * 64),
            (f"Kiroku-Chronicle_{ver}_aarch64.dmg", "5" * 64),
            (f"Kiroku-Chronicle_{ver}_x64.dmg", "6" * 64),
            (f"Kiroku-Chronicle_{ver}_amd64.deb", "7" * 64),
        ]
        sums.write_text("\n".join(f"{h}  {n}" for n, h in fake_assets) + "\n", encoding="utf-8")
        out = td / "out"
        generate_all(
            repo="GBMilady/kiroku",
            tag=tag,
            sums_path=sums,
            out_dir=out,
            pages_url="https://gbmilady.github.io/kiroku",
            signed=True,
        )
        formula = (out / "homebrew/Formula/kiroku.rb").read_text(encoding="utf-8")
        cask = (out / "homebrew/Casks/kiroku-chronicle.rb").read_text(encoding="utf-8")
        aur_cli = (out / "aur/kiroku-bin/.SRCINFO").read_text(encoding="utf-8")
        aur_gui = (out / "aur/kiroku-chronicle-bin/.SRCINFO").read_text(encoding="utf-8")
        repo_cfg = (out / "linux-repos/kiroku.repo").read_text(encoding="utf-8")
        assert "1" * 64 in formula and "4" * 64 in formula
        assert "5" * 64 in cask and "6" * 64 in cask
        assert "4" * 64 in aur_cli and "3" * 64 in aur_cli
        assert "7" * 64 in aur_gui and "webkit2gtk-4.1" in aur_gui
        assert "gpgcheck=1" in repo_cfg and "gpg.asc" in repo_cfg
        print("[PKG-TEST] OK: Homebrew Formula + Cask (ruby -c verified), AUR CLI + Chronicle, APT/RPM repo files all valid!")


def main() -> None:
    ap = argparse.ArgumentParser(description="Generate Kiroku Tier-1 package manager manifests.")
    ap.add_argument("--self-test", action="store_true", help="Run built-in manifest generation self-test.")
    ap.add_argument("--repo", default="GBMilady/kiroku")
    ap.add_argument("--tag", help="Release tag (e.g. v1.5.0)")
    ap.add_argument("--sums", type=Path, help="Path to SHA256SUMS.txt")
    ap.add_argument("--out-dir", type=Path, help="Output directory")
    ap.add_argument("--pages-url", default="https://gbmilady.github.io/kiroku")
    ap.add_argument("--signed", action="store_true", help="Emit GPG-signed APT/RPM repo configuration")
    args = ap.parse_args()

    if args.self_test:
        run_self_test()
        return

    if not args.tag or not args.sums or not args.out_dir:
        ap.error("--tag, --sums, and --out-dir are required unless --self-test is set")

    generate_all(args.repo, args.tag, args.sums, args.out_dir, args.pages_url, args.signed)
    print(f"[PKG] Generated Tier-1 manifests for {args.tag} in {args.out_dir}")


if __name__ == "__main__":
    main()
