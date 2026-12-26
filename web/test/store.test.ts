import { describe, expect, it } from "vitest";
import { wipeLocalData } from "../src/store";

describe("wipeLocalData (sign out)", () => {
  it("forgets the token and removes every saved meeting", async () => {
    const calls: string[] = [];
    await wipeLocalData({
      token: { clear: () => void calls.push("token") },
      sessions: { clear: async () => void calls.push("sessions") },
    });
    expect(calls).toEqual(["token", "sessions"]);
  });

  it("still forgets the token when browser storage fails", async () => {
    let tokenCleared = false;
    await expect(
      wipeLocalData({
        token: { clear: () => { tokenCleared = true; } },
        sessions: { clear: async () => { throw new Error("storage unavailable"); } },
      }),
    ).resolves.toBeUndefined();
    expect(tokenCleared).toBe(true);
  });
});
