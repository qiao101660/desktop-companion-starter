import type { UsagiHitRegionId } from "./UsagiHitRegion";

/**
 * Pointer gesture recognition for the companion.
 *
 * One recogniser owns every pointer interaction so the gesture vocabulary
 * cannot disagree with itself. Buckets:
 *
 *   tap         quick press/release, barely any travel
 *   doubleTap   a second tap on the same region within 260 ms
 *   holdStart   pressed and held in place for 560 ms
 *   holdEnd     released after a hold
 *   pet         repeated direction reversals while pressed (rubbing)
 *   dragStart   sustained straight-line travel — hands off to the OS window drag
 *   dragEnd     the OS drag finished (or we lost the pointer)
 *   cancel      pointercancel / window blur / manual reset
 *
 * Petting versus dragging is decided by *path shape*, not speed: a rub reverses
 * direction, a window drag does not. Once a reversal is seen the press is
 * committed to petting and can no longer start a drag, which is what "摸头与
 * 拖拽不冲突" means in practice. Judging by speed instead would break slow,
 * deliberate window drags.
 */

export type UsagiGestureType =
  | "tap"
  | "doubleTap"
  | "holdStart"
  | "holdEnd"
  | "pet"
  | "dragStart"
  | "dragEnd"
  | "cancel";

export type UsagiGestureSource = "pointer" | "blur" | "watchdog" | "api";

export type UsagiGestureEvent = {
  type: UsagiGestureType;
  region: UsagiHitRegionId | null;
  /** Milliseconds from press to the event (0 for dragStart's follow-ups). */
  durationMs: number;
  /** Completed back-and-forth strokes, for petting. */
  strokes: number;
  source: UsagiGestureSource;
};

export type UsagiGestureState = {
  pressed: boolean;
  region: UsagiHitRegionId | null;
  dragging: boolean;
  petting: boolean;
  holding: boolean;
  strokes: number;
  travel: number;
  durationMs: number;
};

export type UsagiGestureOptions = {
  /** Region under a client-space point, or null when the ray misses. */
  pickRegion: (clientX: number, clientY: number) => UsagiHitRegionId | null;
  /**
   * Start an OS-level window drag. Resolve when the drag loop ends.
   * Return null when there is no native window (plain browser) — the
   * recogniser then ends the drag on pointerup/pointercancel instead.
   */
  beginWindowDrag: () => Promise<void> | null;
  onGesture: (event: UsagiGestureEvent) => void;
};

const TAP_MAX_MS = 320;
const TAP_MAX_TRAVEL = 6;
const HOLD_MS = 560;
/**
 * Straight-line travel needed before a press may become a window drag.
 * Chosen above the amplitude of one petting stroke so the first half-stroke of a
 * rub cannot escalate into a drag before the return leg reveals the reversal.
 */
const DRAG_MIN_TRAVEL = 24;
/** Net displacement / path length. Straight drags score ~1, rubbing scores low. */
const DRAG_MIN_STRAIGHTNESS = 0.72;
/** Horizontal travel that counts as one pet stroke. */
const PET_STROKE_MIN = 5;
const PET_STROKES_BEFORE_EVENT = 3;
const DOUBLE_TAP_MS = 260;

type Press = {
  region: UsagiHitRegionId;
  startX: number;
  startY: number;
  startedAt: number;
  lastX: number;
  lastY: number;
  pathLength: number;
  direction: number;
  reversals: number;
  strokes: number;
  dragging: boolean;
  petting: boolean;
  holding: boolean;
  holdTimer: ReturnType<typeof setTimeout> | null;
};

export class UsagiGestureRecognizer {
  private readonly target: HTMLElement;
  private readonly options: UsagiGestureOptions;
  private press: Press | null = null;
  private lastTap: { region: UsagiHitRegionId; at: number } | null = null;
  private dragWatchdog: ReturnType<typeof setTimeout> | null = null;
  private attached = false;

  constructor(target: HTMLElement, options: UsagiGestureOptions) {
    this.target = target;
    this.options = options;
  }

  attach() {
    if (this.attached) return;
    this.attached = true;
    this.target.addEventListener("pointerdown", this.handlePointerDown);
    // Move/up/cancel live on window: a drag that leaves the 200 px-wide window,
    // or an OS-level drag that swallows the pointer entirely, still reaches us.
    window.addEventListener("pointermove", this.handlePointerMove);
    window.addEventListener("pointerup", this.handlePointerUp);
    window.addEventListener("pointercancel", this.handlePointerCancel);
    window.addEventListener("blur", this.handleWindowBlur);
  }

  detach() {
    if (!this.attached) return;
    this.attached = false;
    this.target.removeEventListener("pointerdown", this.handlePointerDown);
    window.removeEventListener("pointermove", this.handlePointerMove);
    window.removeEventListener("pointerup", this.handlePointerUp);
    window.removeEventListener("pointercancel", this.handlePointerCancel);
    window.removeEventListener("blur", this.handleWindowBlur);
    this.reset("api");
  }

  getState(): UsagiGestureState {
    const press = this.press;
    if (!press) {
      return {
        pressed: false,
        region: null,
        dragging: false,
        petting: false,
        holding: false,
        strokes: 0,
        travel: 0,
        durationMs: 0
      };
    }
    return {
      pressed: true,
      region: press.region,
      dragging: press.dragging,
      petting: press.petting,
      holding: press.holding,
      strokes: press.strokes,
      travel: Math.round(
        Math.hypot(press.lastX - press.startX, press.lastY - press.startY)
      ),
      durationMs: Date.now() - press.startedAt
    };
  }

  /** Abandon the current press without emitting a tap. */
  reset(source: UsagiGestureSource = "api") {
    const press = this.press;
    this.clearTimers();
    this.press = null;
    if (press?.dragging) {
      this.options.onGesture({
        type: "dragEnd",
        region: press.region,
        durationMs: 0,
        strokes: press.strokes,
        source
      });
    }
    if (press) {
      this.options.onGesture({
        type: "cancel",
        region: press.region,
        durationMs: Date.now() - press.startedAt,
        strokes: press.strokes,
        source
      });
    }
  }

  private clearTimers() {
    if (this.press?.holdTimer) {
      clearTimeout(this.press.holdTimer);
      this.press.holdTimer = null;
    }
    if (this.dragWatchdog) {
      clearTimeout(this.dragWatchdog);
      this.dragWatchdog = null;
    }
  }

  private emit(
    type: UsagiGestureType,
    press: Press,
    source: UsagiGestureSource = "pointer",
    durationMs = Date.now() - press.startedAt
  ) {
    this.options.onGesture({
      type,
      region: press.region,
      durationMs,
      strokes: press.strokes,
      source
    });
  }

  private handlePointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    if (this.press) this.reset("watchdog");

    const region = this.options.pickRegion(event.clientX, event.clientY);
    if (!region) return;

    // A press that starts on the character must not also select UI text or
    // start a native text drag.
    event.preventDefault();

    const press: Press = {
      region,
      startX: event.clientX,
      startY: event.clientY,
      startedAt: Date.now(),
      lastX: event.clientX,
      lastY: event.clientY,
      pathLength: 0,
      direction: 0,
      reversals: 0,
      strokes: 0,
      dragging: false,
      petting: false,
      holding: false,
      holdTimer: null
    };

    press.holdTimer = setTimeout(() => {
      if (!this.press || this.press !== press) return;
      if (press.dragging || press.petting) return;
      const travel = Math.hypot(press.lastX - press.startX, press.lastY - press.startY);
      if (travel > TAP_MAX_TRAVEL) return;
      press.holding = true;
      this.emit("holdStart", press);
    }, HOLD_MS);

    this.press = press;
  };

  private handlePointerMove = (event: PointerEvent) => {
    const press = this.press;
    if (!press || press.dragging) return;

    const dx = event.clientX - press.lastX;
    const dy = event.clientY - press.lastY;
    press.lastX = event.clientX;
    press.lastY = event.clientY;
    press.pathLength += Math.hypot(dx, dy);

    // Direction reversals only count horizontal rubbing — that is how a pet
    // reads, and a vertical window drag must never be mistaken for one.
    if (Math.abs(dx) >= PET_STROKE_MIN) {
      const direction = Math.sign(dx);
      if (press.direction !== 0 && direction !== press.direction) {
        press.reversals += 1;
        press.strokes += 1;
        if (!press.petting) {
          // Commit this press to petting and stop the hold timer: a rub is not
          // a "hold", and further travel must not escalate to a window drag.
          press.petting = true;
          if (press.holdTimer) {
            clearTimeout(press.holdTimer);
            press.holdTimer = null;
          }
        }
        if (press.strokes >= PET_STROKES_BEFORE_EVENT) {
          press.strokes = 0;
          this.emit("pet", press);
        }
      }
      press.direction = direction;
    }

    if (press.petting || press.holding) return;

    const travel = Math.hypot(
      event.clientX - press.startX,
      event.clientY - press.startY
    );
    if (travel < DRAG_MIN_TRAVEL) return;

    const straightness = press.pathLength > 0 ? travel / press.pathLength : 0;
    if (straightness < DRAG_MIN_STRAIGHTNESS) return;

    this.beginDrag(press);
  };

  private beginDrag(press: Press) {
    press.dragging = true;
    if (press.holdTimer) {
      clearTimeout(press.holdTimer);
      press.holdTimer = null;
    }
    this.emit("dragStart", press);

    const completion = this.options.beginWindowDrag();
    if (completion) {
      // On Windows the native drag loop blocks until the user drops the window,
      // so this promise is the only reliable "drag finished" signal: the
      // pointerup may be consumed by the OS and never reach the web view.
      completion
        .catch(() => undefined)
        .then(() => {
          if (this.press === press && press.dragging) this.finishDrag(press, "pointer");
        });
      return;
    }

    // Browser fallback: if pointerup never arrives (pointer captured by the
    // window manager), do not leave the pet stuck in a dragging state forever.
    this.dragWatchdog = setTimeout(() => {
      if (this.press === press && press.dragging) this.finishDrag(press, "watchdog");
    }, 6000);
  }

  private finishDrag(press: Press, source: UsagiGestureSource) {
    if (!press.dragging) return;
    press.dragging = false;
    if (this.dragWatchdog) {
      clearTimeout(this.dragWatchdog);
      this.dragWatchdog = null;
    }
    this.emit("dragEnd", press, source);
    if (this.press === press) this.press = null;
  }

  private handlePointerUp = (event: PointerEvent) => {
    const press = this.press;
    if (!press) return;
    if (event.button !== 0) return;

    this.clearTimers();

    if (press.dragging) {
      this.finishDrag(press, "pointer");
      return;
    }

    const duration = Date.now() - press.startedAt;
    const travel = Math.hypot(
      event.clientX - press.startX,
      event.clientY - press.startY
    );
    this.press = null;

    if (press.holding) {
      this.emit("holdEnd", press, "pointer", duration);
      return;
    }

    // A rub ends silently: the petting animation is already playing and a
    // trailing "tap" on top of it would read as an accidental click.
    if (press.petting) return;

    if (travel > TAP_MAX_TRAVEL || duration > TAP_MAX_MS) return;

    const now = Date.now();
    if (
      this.lastTap &&
      this.lastTap.region === press.region &&
      now - this.lastTap.at <= DOUBLE_TAP_MS
    ) {
      this.lastTap = null;
      this.emit("doubleTap", press, "pointer", duration);
      return;
    }

    this.lastTap = { region: press.region, at: now };
    this.emit("tap", press, "pointer", duration);
  };

  private handlePointerCancel = () => {
    const press = this.press;
    if (!press) return;
    this.clearTimers();
    if (press.dragging) {
      this.finishDrag(press, "pointer");
      return;
    }
    this.press = null;
    this.emit("cancel", press, "pointer");
  };

  private handleWindowBlur = () => {
    const press = this.press;
    if (!press) return;
    // Alt-Tab, a click on another app, or the OS moving focus mid-drag: without
    // this the pet would stay "held" and keep whatever pose it reached.
    this.reset("blur");
  };
}
