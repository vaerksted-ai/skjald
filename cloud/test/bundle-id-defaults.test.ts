import { describe, expect, it } from "vitest";
import { loadConfig } from "../src/config.js";

// The app ships under the existing App Store Connect record's bundle id (skjald.vaerksted.ai). A token from
// it carries that id as its audience, and APNs refuses a push whose topic is not the app's bundle id, so both
// defaults must be that id. Deployments that set the variables themselves are unaffected.
const BASE = { DATABASE_URL: "postgres://t:t@localhost:5432/t", OPENROUTER_API_KEY: "x", API_KEYS: "skjald:k", DATA_DIR: "/tmp/skjald-test" };

describe("the app's bundle id defaults", () => {
  it("is the app's id for the Apple identity token's audience and the push topic", () => {
    const cfg = loadConfig(BASE);
    expect(cfg.APPLE_BUNDLE_ID).toBe("skjald.vaerksted.ai");
    expect(cfg.APNS_TOPIC).toBe("skjald.vaerksted.ai");
  });

  it("is overridden by the environment", () => {
    const cfg = loadConfig({ ...BASE, APPLE_BUNDLE_ID: "example.app", APNS_TOPIC: "example.app.push" });
    expect(cfg.APPLE_BUNDLE_ID).toBe("example.app");
    expect(cfg.APNS_TOPIC).toBe("example.app.push");
  });
});
