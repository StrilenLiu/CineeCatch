#!/usr/bin/env python3
"""Inject CineeCatchShareExtension (.appex) into Tauri's generated xcodegen project.yml."""
import os
import re
import sys


def patch_project_yml(yml_text: str, version: str) -> str:
    if "CineeCatchShareExtension:" in yml_text:
        return yml_text

    m_bid = re.search(
        r"PRODUCT_BUNDLE_IDENTIFIER:\s*['\"]?([A-Za-z0-9._-]+)['\"]?", yml_text
    )
    main_bid = m_bid.group(1) if m_bid else "com.strilen.cineecatch"
    ext_bid = f"{main_bid}.ShareExtension"

    # Detect indentation of targets under `targets:` (typically 2 spaces)
    m_targets = re.search(r"^targets:\s*\n([ ]+)([^\s:]+):", yml_text, re.MULTILINE)
    t_indent = m_targets.group(1) if m_targets else "  "
    prop_indent = t_indent + "  "
    item_indent = prop_indent + "  "

    # Embed CineeCatchShareExtension into the main iOS target's dependencies list
    dep_pattern = re.compile(rf"^({re.escape(prop_indent)}dependencies:\s*\n)", re.MULTILINE)
    if dep_pattern.search(yml_text):
        yml_text = dep_pattern.sub(
            rf"\1{item_indent}- target: CineeCatchShareExtension\n{item_indent}  embed: true\n",
            yml_text,
            count=1,
        )
    else:
        plat_pattern = re.compile(
            rf"^({re.escape(prop_indent)}platform:\s*iOS\s*\n)", re.MULTILINE
        )
        yml_text = plat_pattern.sub(
            rf"\1{prop_indent}dependencies:\n{item_indent}- target: CineeCatchShareExtension\n{item_indent}  embed: true\n",
            yml_text,
            count=1,
        )

    ext_lines = [
        f"{t_indent}CineeCatchShareExtension:",
        f"{t_indent}  type: app-extension",
        f"{t_indent}  platform: iOS",
        f'{t_indent}  deploymentTarget: "14.0"',
        f"{t_indent}  sources:",
        f"{t_indent}    - path: ShareExtension",
        f"{t_indent}  settings:",
        f"{t_indent}    base:",
        f"{t_indent}      INFOPLIST_FILE: ShareExtension/Info.plist",
        f'{t_indent}      PRODUCT_BUNDLE_IDENTIFIER: "{ext_bid}"',
        f'{t_indent}      SWIFT_VERSION: "5.0"',
        f'{t_indent}      TARGETED_DEVICE_FAMILY: "1,2"',
        f"{t_indent}      SKIP_INSTALL: YES",
        f"{t_indent}      APPLICATION_EXTENSION_API_ONLY: YES",
        f'{t_indent}      MARKETING_VERSION: "{version}"',
        f'{t_indent}      CURRENT_PROJECT_VERSION: "1"',
        f"{t_indent}      CODE_SIGN_STYLE: Manual",
        f'{t_indent}      DEVELOPMENT_TEAM: ""',
        f"{t_indent}      CODE_SIGNING_ALLOWED: NO",
        f"{t_indent}      CODE_SIGNING_REQUIRED: NO",
    ]
    ext_block = "\n".join(ext_lines) + "\n"

    # Insert right AFTER all existing targets under `targets:` (so main iOS target stays first!)
    m_hdr = re.search(r"^targets:\s*\n", yml_text, re.MULTILINE)
    if m_hdr:
        after_hdr = yml_text[m_hdr.end():]
        m_next_top = re.search(r"^[A-Za-z0-9_-]+:", after_hdr, re.MULTILINE)
        if m_next_top:
            insert_at = m_hdr.end() + m_next_top.start()
            yml_text = yml_text[:insert_at] + ext_block + yml_text[insert_at:]
        else:
            if not yml_text.endswith("\n"):
                yml_text += "\n"
            yml_text += ext_block
    else:
        if not yml_text.endswith("\n"):
            yml_text += "\n"
        yml_text += "targets:\n" + ext_block

    return yml_text


def main() -> None:
    path = sys.argv[1] if len(sys.argv) > 1 else "src-tauri/gen/apple/project.yml"
    ver = sys.argv[2] if len(sys.argv) > 2 else os.environ.get("VER_IOS", "0.42.0")
    raw = open(path, "r", encoding="utf-8").read()
    patched = patch_project_yml(raw, ver)
    open(path, "w", encoding="utf-8").write(patched)
    print(f"Patched {path} with CineeCatchShareExtension (v{ver})")


if __name__ == "__main__":
    main()
