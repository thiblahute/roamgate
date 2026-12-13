/**
 * The page's dictations (Dictation.tsx's useDictation) and the Android
 * app's back gesture. In the app's WebView, a swipe in from the screen's
 * edge while the page dictates cancels the dictation (nothing is typed)
 * instead of going back.
 *
 * The contract with the app (android-rust's MainActivity and the init
 * script of its src-tauri/src/lib.rs, which say the same):
 *
 * - Page to app: `window.RoamgateApp.dictating(on)` when the first of the
 *   page's dictations starts (true) and when the last one ends (false), a
 *   dictation counting from the tap until its text is typed, it is
 *   cancelled, or it fails. Only when the bridge has `dictating`: a browser
 *   or an older app has none, and nothing changes there.
 * - App to page: on the back gesture while the page said true, the app
 *   dispatches a cancelable `roamgate:cancel-dictation` event on `window`.
 *   The page cancels every dictation under way and calls preventDefault;
 *   an event nobody prevented (the page had none: it reloaded, say) lets
 *   the app go back as it would have.
 */
export const CANCEL_DICTATION_EVENT = "roamgate:cancel-dictation";

/** The dictations under way, each by its cancel. */
const running = new Set<() => void>();
let listening = false;

function tellApp(on: boolean) {
  const page = (globalThis.window ?? globalThis) as { RoamgateApp?: unknown };
  const bridge = page.RoamgateApp;
  if (!bridge || typeof bridge !== "object") return;
  const dictating = (bridge as { dictating?: unknown }).dictating;
  if (typeof dictating !== "function") return;
  try {
    (dictating as (on: boolean) => void).call(bridge, on);
  } catch {
    // The app went away meanwhile: its back gesture is its own again.
  }
}

function onCancel(event: Event) {
  if (!running.size) return;
  event.preventDefault();
  for (const cancel of [...running]) cancel();
}

/**
 * A dictation started: `cancel` drops it when the app's back gesture
 * comes. Returns what to call once it ended.
 */
export function dictationRunning(cancel: () => void): () => void {
  const page: Pick<Window, "addEventListener"> | undefined =
    globalThis.window ?? globalThis;
  if (!listening && typeof page?.addEventListener === "function") {
    page.addEventListener(CANCEL_DICTATION_EVENT, onCancel);
    listening = true;
  }
  running.add(cancel);
  if (running.size === 1) tellApp(true);
  let ended = false;
  return () => {
    if (ended) return;
    ended = true;
    running.delete(cancel);
    if (!running.size) tellApp(false);
  };
}
