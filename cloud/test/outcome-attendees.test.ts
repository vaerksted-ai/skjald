import { describe, expect, it } from "vitest";
import { outcomePrompt } from "../src/outcome.js";
import { JobRequest } from "../src/types.js";

const lines = [{ start: 3, end: 5, speaker: null, text: "Mette will send the plan" }];

describe("attendee names in the write-up", () => {
  it("lists the attendees as spelling hints before the transcript", () => {
    const prompt = outcomePrompt(lines, "da", ["Mette Sørensen", " Jonas ", ""]);
    expect(prompt).toBe("Language: da\n\nAttendees: Mette Sørensen, Jonas\n\nTranscript:\n[00:03] Mette will send the plan");
  });

  it("changes nothing when the meeting has no calendar event", () => {
    const withNone = outcomePrompt(lines, "en");
    expect(withNone).toBe(outcomePrompt(lines, "en", []));
    expect(withNone).not.toContain("Attendees");
  });

  it("accepts a request without attendees and one with them", () => {
    const base = { source: "iphone" as const };
    expect(JobRequest.parse(base).attendees).toEqual([]);
    expect(JobRequest.parse({ ...base, attendees: ["Mette"] }).attendees).toEqual(["Mette"]);
    expect(JobRequest.safeParse({ ...base, attendees: Array(21).fill("A") }).success).toBe(false);
  });
});
