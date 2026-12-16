// A small React wrapper around CodeMirror 6. The editor owns its text: `initialValue` is
// read once, and changes come out through `onChange`.

import { useEffect, useImperativeHandle, useRef, type Ref } from "react";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { json } from "@codemirror/lang-json";
import { bracketMatching } from "@codemirror/language";
import { EditorState, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import type { ExpressionMode } from "../../../../api/types.ts";
import { caviarExpressionLanguage, caviarTemplateLanguage } from "./caviarLanguage.ts";
import { caviarTheme } from "./caviarTheme.ts";

export interface CodeMirrorHandle {
  /** Replaces the selection and puts the cursor `cursorOffset` into the new text. */
  insertText: (text: string, cursorOffset: number) => void;
  /** Replaces the whole text (can be undone). */
  setText: (text: string) => void;
  getText: () => string;
  getSelection: () => { from: number; to: number };
  focus: () => void;
}

const setErrorPos = StateEffect.define<number | null>();

/** Underlines the character at the reported error position, or the last one at the end. */
const errorMark = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    let next = marks.map(tr.changes);
    for (const effect of tr.effects) {
      if (!effect.is(setErrorPos)) continue;
      const length = tr.state.doc.length;
      if (effect.value === null || length === 0) next = Decoration.none;
      else {
        const from = Math.min(Math.max(0, effect.value), length - 1);
        next = Decoration.set(Decoration.mark({ class: "cm-syntax-error" }).range(from, from + 1));
      }
    }
    return next;
  },
  provide: (field) => EditorView.decorations.from(field),
});

function languageFor(mode: ExpressionMode) {
  if (mode === "json") return json();
  return mode === "template" ? caviarTemplateLanguage : caviarExpressionLanguage;
}

export default function CodeMirrorEditor({
  initialValue,
  mode,
  onChange,
  onSaveShortcut,
  errorPos,
  ariaLabel,
  ref,
}: {
  initialValue: string;
  mode: ExpressionMode;
  onChange: (value: string) => void;
  /** Ctrl/Cmd+Enter or Ctrl/Cmd+S. */
  onSaveShortcut?: () => void;
  /** UTF-16 offset of a syntax error. */
  errorPos?: number | null;
  ariaLabel: string;
  ref?: Ref<CodeMirrorHandle>;
}) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  // The editor is created once; its listeners read the latest props from here.
  const latest = useRef({ initialValue, onChange, onSaveShortcut });
  useEffect(() => {
    latest.current = { initialValue, onChange, onSaveShortcut };
  });

  useEffect(() => {
    if (!host.current) return;
    const save = () => {
      latest.current.onSaveShortcut?.();
      return true;
    };
    const editor = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: latest.current.initialValue,
        extensions: [
          lineNumbers(),
          highlightActiveLine(),
          highlightActiveLineGutter(),
          drawSelection(),
          bracketMatching(),
          history(),
          // Before the defaults, and kept away from the Studio's own Ctrl+S.
          keymap.of([
            { key: "Mod-Enter", run: save, stopPropagation: true },
            { key: "Mod-s", run: save, preventDefault: true, stopPropagation: true },
            ...defaultKeymap,
            ...historyKeymap,
          ]),
          EditorView.lineWrapping,
          EditorView.contentAttributes.of({ "aria-label": ariaLabel }),
          EditorView.updateListener.of((u) => {
            if (u.docChanged) latest.current.onChange(u.state.doc.toString());
          }),
          languageFor(mode),
          caviarTheme,
          errorMark,
        ],
      }),
    });
    view.current = editor;
    // After the modal has focused its own panel.
    const frame = requestAnimationFrame(() => {
      editor.focus();
      editor.dispatch({ selection: { anchor: editor.state.doc.length }, scrollIntoView: true });
    });
    return () => {
      cancelAnimationFrame(frame);
      editor.destroy();
      view.current = null;
    };
  }, [mode, ariaLabel]);

  useEffect(() => {
    view.current?.dispatch({ effects: setErrorPos.of(errorPos ?? null) });
  }, [errorPos]);

  useImperativeHandle(
    ref,
    () => ({
      insertText(text, cursorOffset) {
        const v = view.current;
        if (!v) return;
        const { from, to } = v.state.selection.main;
        v.dispatch({
          changes: { from, to, insert: text },
          selection: { anchor: from + cursorOffset },
          scrollIntoView: true,
          userEvent: "input",
        });
        v.focus();
      },
      setText(text) {
        const v = view.current;
        if (!v) return;
        v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: text }, userEvent: "input" });
        v.focus();
      },
      getText: () => view.current?.state.doc.toString() ?? "",
      getSelection() {
        const { from, to } = view.current?.state.selection.main ?? { from: 0, to: 0 };
        return { from, to };
      },
      focus: () => view.current?.focus(),
    }),
    [],
  );

  return <div ref={host} className="h-full min-h-0 overflow-hidden" />;
}
