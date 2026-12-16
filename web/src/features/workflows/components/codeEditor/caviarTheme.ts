// CodeMirror look built from the app's CSS variables, so it follows the active theme.

import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { tags as t } from "@lezer/highlight";

const theme = EditorView.theme({
  "&": { height: "100%", backgroundColor: "var(--bg-canvas)", color: "var(--text-primary)", fontSize: "13px" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.55" },
  ".cm-content": { caretColor: "var(--text-bright)" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--text-bright)" },
  ".cm-gutters": {
    backgroundColor: "var(--bg-chrome)",
    color: "var(--text-muted)",
    borderRight: "1px solid var(--border-subtle)",
  },
  // Translucent: the selection is drawn behind the active line.
  ".cm-activeLine": { backgroundColor: "color-mix(in srgb, var(--bg-hover) 45%, transparent)" },
  ".cm-activeLineGutter": { backgroundColor: "var(--bg-hover)", color: "var(--text-bright)" },
  ".cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": {
    backgroundColor: "color-mix(in srgb, var(--accent-blue) 30%, transparent)",
  },
  "&.cm-focused .cm-matchingBracket": {
    backgroundColor: "color-mix(in srgb, var(--accent-blue) 25%, transparent)",
    color: "inherit",
  },
  "&.cm-focused .cm-nonmatchingBracket": {
    backgroundColor: "color-mix(in srgb, var(--accent-red) 25%, transparent)",
    color: "inherit",
  },
  ".cm-syntax-error": {
    textDecoration: "underline wavy var(--accent-red)",
    textUnderlineOffset: "3px",
    backgroundColor: "color-mix(in srgb, var(--accent-red) 15%, transparent)",
  },
});

const highlight = HighlightStyle.define([
  { tag: [t.function(t.variableName), t.propertyName], color: "var(--accent-blue)" },
  { tag: t.variableName, color: "var(--accent-cyan)" },
  { tag: t.string, color: "var(--accent-green)" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "var(--accent-amber)" },
  { tag: [t.operator, t.special(t.brace)], color: "var(--accent-purple)" },
  { tag: [t.punctuation, t.separator, t.bracket], color: "var(--text-muted)" },
  { tag: t.invalid, color: "var(--accent-red)" },
]);

export const caviarTheme: Extension = [theme, syntaxHighlighting(highlight)];
