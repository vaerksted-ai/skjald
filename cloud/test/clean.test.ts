import { describe, expect, it } from "vitest";
import { cleanLines, isRepeatLoop, isStockPhrase, isVocabularyEcho } from "../src/clean.js";
import { checkMoments } from "../src/outcome.js";
import type { Outcome, ResultLine } from "../src/types.js";

const line = (text: string, start = 0): ResultLine => ({ start, end: start + 2, speaker: null, text });

describe("what a speech model writes over silence", () => {
  it("drops a line that is only a stock phrase", () => {
    expect(isStockPhrase("Thank you for watching!")).toBe(true);
    expect(isStockPhrase("[Applause]")).toBe(true);
    expect(isStockPhrase("Danske tekster af Nicolai Winther Jensen")).toBe(true);
    expect(isStockPhrase("... tak fordi du lyttede med.")).toBe(true);
    expect(isStockPhrase("aaaaaaaaaaaaaaa")).toBe(true);
  });

  it("keeps a real sentence that holds one", () => {
    expect(isStockPhrase("Der var latter og laughter i lokalet, men vi nåede at tale om budgettet bagefter.")).toBe(false);
    expect(isStockPhrase("Tak fordi du lyttede med, vi ses i morgen klokken ni til budgetmødet i udvalget.")).toBe(false);
    expect(isStockPhrase("Vi skal have talt om budgettet i næste uge, tak.")).toBe(false);
  });

  it("drops a loop but not ordinary speech", () => {
    expect(isRepeatLoop("ja ja ja ja ja ja ja ja")).toBe(true);
    expect(isRepeatLoop("Vi skal have talt om budgettet i næste uge")).toBe(false);
    expect(isRepeatLoop("nej nej")).toBe(false);
  });

  it("drops the hint list read back, not one or two of its words", () => {
    const vocabulary = ["Hjørring", "Ørsted", "Mette Fog", "Kasper"];
    expect(isVocabularyEcho("Hjørring, Ørsted, Mette Fog.", vocabulary)).toBe(true);
    expect(isVocabularyEcho("ørsted mette fog kasper", vocabulary)).toBe(true);
    expect(isVocabularyEcho("Mette Fog", vocabulary)).toBe(false);
    expect(isVocabularyEcho("Hjørring, Ørsted", vocabulary)).toBe(false);
    expect(isVocabularyEcho("Ørsted, Hjørring, Mette Fog", vocabulary)).toBe(false);
    expect(isVocabularyEcho("Hjørring, Ørsted, Mette Fog", ["Hjørring", "Ørsted"])).toBe(false);
  });

  it("cleanLines keeps the real lines in order", () => {
    const lines = [line("Vi starter med budgettet", 0), line("Thank you for watching", 5), line("Hjørring, Ørsted, Mette Fog", 9), line("Det er vedtaget", 12)];
    expect(cleanLines(lines, ["Hjørring", "Ørsted", "Mette Fog"]).map((l) => l.text)).toEqual(["Vi starter med budgettet", "Det er vedtaget"]);
  });
});

describe("moments in a written outcome", () => {
  const lines = [line("one", 3.4), line("two", 75.9), line("three", 120)];
  const outcome: Outcome = {
    summary: "S",
    sections: [{ heading: "H", items: [{ t: 3, text: "a" }, { t: 4, text: "b" }, { t: 500, text: "c" }, { t: null, text: "d" }] }],
    decisions: [{ t: 75, text: "x", owner: null }, { t: 99, text: "y", owner: null }],
    actions: [{ t: 120, text: "z", owner: "Anna" }, { t: 7, text: "w", owner: null }],
  };

  it("keeps a moment a line has (a second either way) and nulls the rest, never touching the words", () => {
    const out = checkMoments(outcome, lines);
    expect(out.sections![0]!.items.map((i) => i.t)).toEqual([3, 4, null, null]);
    expect(out.decisions.map((i) => i.t)).toEqual([75, null]);
    expect(out.actions.map((i) => i.t)).toEqual([120, null]);
    expect(out.actions.map((i) => i.text)).toEqual(["z", "w"]);
    expect(out.actions[0]!.owner).toBe("Anna");
  });

  it("leaves an outcome with no sections without sections", () => {
    const { sections: _unused, ...flat } = outcome;
    expect("sections" in checkMoments(flat, lines)).toBe(false);
  });
});
