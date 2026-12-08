// Window-wide shortcuts leave typing alone: a text field or a code tab gets its own keys.

/** True when `e` happened in a text field, a select or an editable area (a code tab). */
export function isTyping(e: Event): boolean {
  const t = e.target;
  if (!(t instanceof HTMLElement)) return false;
  if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement) return true;
  return t.isContentEditable || t.closest(".cm-editor") !== null;
}
