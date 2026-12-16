// Highlighting for Caviar expressions and `{{ }}` templates. Only colors: the server's
// parser decides what is valid.

import { StreamLanguage, type StringStream } from "@codemirror/language";
import { tags } from "@lezer/highlight";

interface ExprState {
  /** Inside a `"..."` literal, which may span lines. */
  inString: boolean;
  /** Open `{` of map literals. */
  depth: number;
}

interface TemplateState extends ExprState {
  inBraces: boolean;
}

function stringToken(stream: StringStream, state: ExprState): string {
  while (!stream.eol()) {
    const c = stream.next();
    if (c === "\\") stream.next();
    else if (c === '"') {
      state.inString = false;
      break;
    }
  }
  return "string";
}

function exprToken(stream: StringStream, state: ExprState): string | null {
  if (state.inString) return stringToken(stream, state);
  if (stream.eatSpace()) return null;
  if (stream.eat('"')) {
    state.inString = true;
    return stringToken(stream, state);
  }
  if (stream.match(/^\d+(\.\d+)?/)) return "number";
  if (stream.match(/^(==|!=|<=|>=|&&|\|\||\?\?|[<>!-])/)) return "operator";
  if (stream.match(/^(true|false|null)(?![\w.-])/)) return "atom";
  if (stream.match(/^[A-Za-z_][\w-]*(?=\s*\()/)) return "function";
  // `$`, `$input.a.0`, `node.$branch`, `node."odd key"`.
  if (stream.match(/^(\$[\w-]*|[A-Za-z_][\w-]*)(\.(\$?[\w-]+|"([^"\\]|\\.)*"))*/)) return "variableName";
  const c = stream.next();
  if (c === "{") state.depth++;
  else if (c === "}" && state.depth > 0) state.depth--;
  return c && "()[]{},:".includes(c) ? "punctuation" : "invalid";
}

const tokenTable = {
  function: tags.function(tags.variableName),
  templateBrace: tags.special(tags.brace),
};

export const caviarExpressionLanguage = StreamLanguage.define<ExprState>({
  name: "caviar-expression",
  startState: () => ({ inString: false, depth: 0 }),
  token: exprToken,
  tokenTable,
});

export const caviarTemplateLanguage = StreamLanguage.define<TemplateState>({
  name: "caviar-template",
  startState: () => ({ inBraces: false, inString: false, depth: 0 }),
  token(stream, state) {
    if (state.inBraces) {
      if (!state.inString && state.depth === 0 && stream.match("}}")) {
        state.inBraces = false;
        return "templateBrace";
      }
      return exprToken(stream, state);
    }
    if (stream.match("{{")) {
      state.inBraces = true;
      state.inString = false;
      state.depth = 0;
      return "templateBrace";
    }
    // Plain text up to the next placeholder.
    stream.next();
    while (!stream.eol() && !stream.match("{{", false)) stream.next();
    return null;
  },
  tokenTable,
});
