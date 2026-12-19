/** Fixed-delay polling: start a new round only after the previous one settles.
 * Setting a new interval while busy applies after the current round. Zero stops it.
 */
export function createPoller(task: () => Promise<void>, onError: (e: unknown) => void) {
  let delay = 0;
  let running = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  function schedule() {
    if (delay <= 0 || running) return;
    timer = setTimeout(async () => {
      timer = undefined;
      running = true;
      try { await task(); } catch (e) { onError(e); }
      finally { running = false; schedule(); }
    }, delay);
  }
  return (ms: number) => {
    delay = ms;
    clearTimeout(timer);
    timer = undefined;
    schedule();
  };
}
