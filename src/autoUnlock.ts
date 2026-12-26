/** A dialog that closes can move the focus around for a moment. That isn't someone leaving. */
const SETTLE = 1000;

/**
 * Asks for Touch ID or Windows Hello when the person comes back to a locked window, so they don't have to press
 * Unlock first. After a cancel it stays quiet until they have been away.
 */
export class AutoUnlock {
  #open: () => Promise<void>;
  #now: () => number;
  #due = false;
  #asking = false;
  #askedAt = -Infinity;
  #byHand = false;

  constructor(open: () => Promise<void>, now = Date.now) {
    this.#open = open;
    this.#now = now;
  }

  async ask() {
    if (this.#asking) return;
    this.#asking = true;
    this.#due = false;
    try {
      await this.#open();
    } finally {
      this.#asking = false;
      this.#askedAt = this.#now();
    }
  }

  /** The next lock is the person's own choice, so it shouldn't be followed by a question. */
  lockingByHand() {
    this.#byHand = true;
  }

  locked() {
    this.#due = !this.#byHand;
    this.#byHand = false;
  }

  left() {
    if (!this.#asking && this.#now() - this.#askedAt > SETTLE) this.#due = true;
  }

  /** Call on every sign of someone in front of the window. */
  present() {
    if (this.#due) void this.ask();
  }
}
