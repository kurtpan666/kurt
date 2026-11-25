/**
 * Sub- and superscripts in the plain text of statements, as Kurt writes
 * them when it reads a PDF or LaTeX source: `Adv^{prg}_G(D_1)`, `2^{-n}`,
 * `Adv^prg_G`. A scripted part is a braced group or a run of letters and
 * digits after `^` or `_`.
 */
export type ScriptPart = string | { sup: boolean; body: ScriptPart[] };

export function scriptParts(s: string): ScriptPart[] {
  const out: ScriptPart[] = [];
  let text = "";
  let i = 0;
  while (i < s.length) {
    const c = s[i];
    const prev = i > 0 ? s[i - 1] : " ";
    if ((c === "^" || c === "_") && i + 1 < s.length && !/\s/.test(prev)) {
      let body: string | null = null;
      let end = i + 1;
      if (s[i + 1] === "{") {
        let depth = 0;
        for (let j = i + 1; j < s.length; j++) {
          if (s[j] === "{") depth++;
          else if (s[j] === "}" && --depth === 0) {
            body = s.slice(i + 2, j);
            end = j + 1;
            break;
          }
        }
      } else {
        // A run of letters and digits, with a leading sign: `2^-n`, `Adv^prg`.
        const m = /^[+\-]?[\p{L}\p{N}′*]+/u.exec(s.slice(i + 1));
        if (m) {
          body = m[0];
          end = i + 1 + m[0].length;
        }
      }
      if (body !== null && body.length > 0) {
        if (text) out.push(text);
        text = "";
        out.push({ sup: c === "^", body: scriptParts(body) });
        i = end;
        continue;
      }
    }
    text += c;
    i++;
  }
  if (text) out.push(text);
  return out;
}
