#!/usr/bin/env python3
"""Make assets/grace-themes.json (GPUI Component theme format) from the IDE's own
Grace Dark and Grace Light VS Code themes, so both apps share one palette.

    python3 tools/gen_theme.py   (run from native/twirl-native)
"""
import json, os

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "..", "..", "..", "src", "stable", "extensions", "grace", "themes")

UI = {  # GPUI Component key -> VS Code color key
    "background": "editor.background",
    "foreground": "foreground",
    "border": "sideBar.border",
    "window.border": "sideBar.border",
    "caret": "editorCursor.foreground",
    "ring": "focusBorder",
    "link": "textLink.foreground",
    "link.hover": "textLink.activeForeground",
    "link.active": "textLink.activeForeground",
    "muted.background": "input.background",
    "muted.foreground": "descriptionForeground",
    "input.border": "input.border",
    "primary.background": "button.background",
    "primary.foreground": "button.foreground",
    "primary.hover.background": "button.hoverBackground",
    "primary.active.background": "button.hoverBackground",
    "secondary.background": "button.secondaryBackground",
    "secondary.foreground": "button.secondaryForeground",
    "secondary.hover.background": "button.secondaryHoverBackground",
    "secondary.active.background": "button.secondaryHoverBackground",
    "accent.background": "list.hoverBackground",
    "accent.foreground": "foreground",
    "list.background": "sideBar.background",
    "list.hover.background": "list.hoverBackground",
    "list.active.background": "list.activeSelectionBackground",
    "list.active.border": "focusBorder",
    "list.highlight.foreground": "textLink.foreground",
    "popover.background": "editorWidget.background",
    "popover.foreground": "foreground",
    "selection.background": "editor.selectionBackground",
    "sidebar.background": "sideBar.background",
    "sidebar.foreground": "foreground",
    "sidebar.border": "sideBar.border",
    "sidebar.accent.background": "list.activeSelectionBackground",
    "sidebar.accent.foreground": "foreground",
    "sidebar.primary.background": "button.background",
    "sidebar.primary.foreground": "button.foreground",
    "tab.background": "tab.inactiveBackground",
    "tab.foreground": "tab.inactiveForeground",
    "tab.active.background": "tab.activeBackground",
    "tab.active.foreground": "tab.activeForeground",
    "tab_bar.background": "editorGroupHeader.tabsBackground",
    "title_bar.background": "titleBar.activeBackground",
    "title_bar.border": "titleBar.border",
    "status_bar.background": "statusBar.background",
    "status_bar.border": "panel.border",
    "progress_bar.background": "progressBar.background",
    "danger.background": "errorForeground",
    "success.background": "gitDecoration.addedResourceForeground",
    "warning.background": "list.warningForeground",
    "base.green": "terminal.ansiGreen",
    "base.red": "terminal.ansiRed",
    "base.blue": "terminal.ansiBlue",
    "base.yellow": "terminal.ansiYellow",
    "scrollbar.thumb.background": "scrollbarSlider.background",
    "scrollbar.thumb.hover.background": "scrollbarSlider.hoverBackground",
}
EDITOR = {
    "editor.foreground": "editor.foreground",
    "editor.background": "editor.background",
    "editor.active_line.background": "editor.lineHighlightBackground",
    "editor.line_number": "editorLineNumber.foreground",
    "editor.active_line_number": "editorLineNumber.activeForeground",
}
SYNTAX = {  # tree-sitter capture -> TextMate scope looked up in tokenColors
    "comment": "comment", "comment.doc": "comment",
    "keyword": "keyword", "operator": "keyword.operator", "punctuation": "punctuation",
    "punctuation.bracket": "punctuation", "punctuation.delimiter": "punctuation",
    "string": "string", "string.escape": "constant.character.escape", "string.regex": "string.regexp",
    "string.special": "string", "string.special.symbol": "constant.language", "text.literal": "string",
    "text.code.span": "markup.inline.raw",
    "number": "constant.numeric", "boolean": "constant.language", "constant": "constant.language",
    "function": "entity.name.function", "function.method": "entity.name.function",
    "constructor": "entity.name.class", "type": "entity.name.type", "type.builtin": "storage.type.primitive",
    "variable": "variable", "variable.parameter": "variable.parameter", "variable.special": "keyword",
    "property": "variable.other.property", "attribute": "entity.other.attribute-name",
    "tag": "entity.name.tag", "label": "entity.name.namespace", "namespace": "entity.name.namespace",
    "title": "markup.heading", "link_text": "markup.underline.link", "link_uri": "markup.underline.link",
    "emphasis": "markup.italic", "emphasis.strong": "markup.bold", "embedded": "variable",
}

def token_style(tokens, scope):
    for t in tokens:
        scopes = t.get("scope", [])
        scopes = [scopes] if isinstance(scopes, str) else scopes
        if scope in scopes:
            s = t["settings"]
            out = {}
            if "foreground" in s:
                out["color"] = s["foreground"]
            fs = s.get("fontStyle", "")
            if "italic" in fs:
                out["font_style"] = "italic"
            if "bold" in fs:
                out["font_weight"] = 700
            return out
    return None

def convert(path):
    with open(path, encoding="utf-8") as f:
        vs = json.load(f)
    c = vs["colors"]
    colors = {k: c[v] for k, v in UI.items() if v in c}
    hl = {k: c[v] for k, v in EDITOR.items() if v in c}
    syntax = {}
    for cap, scope in SYNTAX.items():
        st = token_style(vs["tokenColors"], scope)
        if st:
            syntax[cap] = st
    hl["syntax"] = syntax
    return {"name": vs["name"], "mode": vs["type"], "colors": colors, "highlight": hl}

def main():
    themes = [convert(os.path.join(SRC, f"grace-{m}-color-theme.json")) for m in ("dark", "light")]
    out = {"name": "Grace", "author": "GraceOS", "themes": themes}
    dst = os.path.join(HERE, "..", "assets", "grace-themes.json")
    with open(dst, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
        f.write("\n")
    print("wrote", os.path.normpath(dst))

if __name__ == "__main__":
    main()
