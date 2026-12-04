import type { BehaviorIntent } from "./policy";
import type { UsagiMode } from "../avatar/UsagiScene";

export type AvatarBehaviorController = {
  getMode: () => UsagiMode | null;
  setMode: (mode: UsagiMode) => void;
  playHappy: () => void;
  playSurprised: () => void;
  touchEar: (side: "L" | "R", strength?: number) => void;
  debugPlayClip?: (name: "Blink" | "EarWiggle") => boolean;
};

/**
 * Intent-to-existing-animation adapter. It never creates a rig, writes a root
 * transform, or touches the three ear bones directly.
 */
export class EmotionController {
  private curiousSide: "L" | "R" = "L";

  private readonly controller: AvatarBehaviorController;

  constructor(controller: AvatarBehaviorController) {
    this.controller = controller;
  }

  apply(intent: BehaviorIntent): void {
    if (intent.wakeFromSleep) {
      this.controller.setMode("idle");
    }
    switch (intent.kind) {
      case "Idle":
      case "Study":
      case "Calm":
        this.setMode("idle");
        return;
      case "Rest":
      case "Sleep":
        this.setMode("sleepy");
        return;
      case "WakeUp":
        this.controller.setMode("idle");
        this.controller.touchEar("R", 0.6);
        return;
      case "Happy":
      case "Celebrate":
        this.setMode("idle");
        this.controller.playHappy();
        return;
      case "Surprised":
        this.controller.playSurprised();
        return;
      case "Curious":
        this.controller.touchEar(this.curiousSide, 0.7);
        this.curiousSide = this.curiousSide === "L" ? "R" : "L";
        return;
      case "Blink":
        this.controller.debugPlayClip?.("Blink");
        return;
      case "EarWiggle":
        this.controller.debugPlayClip?.("EarWiggle");
        return;
      default:
        return;
    }
  }

  private setMode(mode: UsagiMode): void {
    if (this.controller.getMode() !== mode) this.controller.setMode(mode);
  }
}
