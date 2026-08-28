import { describe, expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import React from "react";
import {
  SessionStateBadge,
  type SessionLifecycleState,
} from "../../src/components/session/SessionStateBadge";

/**
 * Snapshot-ish assertions for the six lifecycle-state variants + the
 * regression gate Magnus called out: a row rendered across every state
 * transition must never render as empty (vanishing session bug).
 */

function render(props: Parameters<typeof SessionStateBadge>[0]): string {
  return renderToStaticMarkup(React.createElement(SessionStateBadge, props));
}

describe("SessionStateBadge — five variants render distinctly", () => {
  test("intended shows Waiting label with amber hollow ring", () => {
    const html = render({ state: "intended" });
    expect(html).toContain("Waiting…");
    expect(html).toContain('aria-label="Waiting to record"');
    // Distinct from capturing: hollow ring, not filled.
    expect(html).toContain("border-amber-600");
    expect(html).not.toContain("bg-red-500");
  });

  test("capturing shows Recording label with red dot", () => {
    const html = render({ state: "capturing" });
    expect(html).toContain("Recording…");
    expect(html).toContain('aria-label="Recording"');
    expect(html).toContain("bg-red-500");
  });

  test("finalizing sub-stages surface as distinct labels", () => {
    expect(render({ state: "finalizing", finalizingStage: "stopping" })).toContain("Stopping…");
    expect(render({ state: "finalizing", finalizingStage: "processing" })).toContain(
      "Processing…",
    );
    expect(render({ state: "finalizing", finalizingStage: "saving" })).toContain("Saving…");
    // No stage → generic label.
    expect(render({ state: "finalizing" })).toContain("Finalizing…");
  });

  test("saved renders checkmark + duration", () => {
    const html = render({ state: "saved", duration: "42m" });
    expect(html).toContain("42m · Saved");
    expect(html).toContain("✓");
  });

  test("saved without duration still renders", () => {
    expect(render({ state: "saved" })).toContain("Saved");
  });

  test("failed surfaces the T3 user-facing string for known reasons", () => {
    const html = render({ state: "failed", failureReason: "mic_access_denied" });
    expect(html).toContain("Failed — microphone access denied");
  });

  test("failed with unknown reason falls back to the frozen 'recording error' copy", () => {
    const html = render({ state: "failed", failureReason: "novel_reason_never_enumerated" });
    expect(html).toContain("Failed — recording error");
  });

  test("stopped is visually distinct from saved", () => {
    const savedHtml = render({ state: "saved", duration: "1m" });
    const stoppedHtml = render({ state: "stopped" });
    expect(stoppedHtml).toContain("Stopped");
    expect(stoppedHtml).not.toContain("✓");
    // Hollow-ring marker present on stopped, checkmark absent — reviewer
    // acceptance criterion "distinguishable at a glance".
    expect(stoppedHtml).toContain("border");
    expect(savedHtml).toContain("✓");
  });

  test("unknown state renders null (no blank row artifacts)", () => {
    expect(render({ state: null })).toBe("");
    expect(render({ state: undefined })).toBe("");
    expect(render({ state: "weirdo-unknown" })).toBe("");
  });
});

describe("SessionStateBadge — row-never-disappears (Magnus regression gate)", () => {
  test("walking a row through every lifecycle state always renders visible content", () => {
    // Simulates the mock-transition sequence for a single row from creation
    // to terminal. Regardless of transition, the badge must render *some*
    // visible copy — never an empty string, never null on a live/terminal row.
    const sequence: {
      state: SessionLifecycleState;
      finalizingStage?: "stopping" | "processing" | "saving";
      failureReason?: string;
    }[] = [
      { state: "intended" },
      { state: "capturing" },
      { state: "finalizing", finalizingStage: "stopping" },
      { state: "finalizing", finalizingStage: "processing" },
      { state: "finalizing", finalizingStage: "saving" },
      { state: "saved" },
    ];

    for (const step of sequence) {
      const html = render(step);
      expect(html.length).toBeGreaterThan(0);
      expect(html).toContain("aria-label");
    }

    // Also the failure branch: intended → failed and capturing → failed.
    for (const state of ["intended", "capturing"] as const) {
      const html = render({ state: "failed", failureReason: "mic_access_lost" });
      expect(html).toContain("Failed — microphone was disconnected mid-call");
      expect(html.length).toBeGreaterThan(0);
      // (state var referenced to keep the linter honest about coverage;
      // both intended→failed and capturing→failed produce the same badge.)
      void state;
    }

    // And the clean-abort branch: capturing → stopped.
    const stoppedHtml = render({ state: "stopped" });
    expect(stoppedHtml).toContain("Stopped");
    expect(stoppedHtml.length).toBeGreaterThan(0);
  });
});
