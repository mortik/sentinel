/**
 * Enter sends; ⌘/Ctrl+Enter and Shift+Enter insert a new line. Enter while an
 * input method is composing (e.g. Japanese) confirms the composition instead.
 */
export function enterToSend(event: KeyboardEvent, send: () => void) {
  if (event.key !== "Enter" || event.isComposing || event.shiftKey) return;
  event.preventDefault();
  if (!event.metaKey && !event.ctrlKey) {
    send();
    return;
  }
  const field = event.target as HTMLTextAreaElement;
  field.setRangeText("\n", field.selectionStart, field.selectionEnd, "end");
  field.dispatchEvent(new Event("input", { bubbles: true }));
}
