import { describe, expect, it } from "vitest";
import { Hono } from "hono";
import { corsMiddleware, parseOrigins } from "../src/middleware/cors.js";

const appWith = (origins: string) => {
  const app = new Hono();
  app.use("*", corsMiddleware({ CORS_ALLOWED_ORIGINS: origins }));
  app.use("/v1/*", async (c, next) => (c.req.header("authorization") ? next() : c.json({ error: "Unauthorized" }, 401)));
  app.get("/v1/me", (c) => c.json({ ok: true }));
  return app;
};

describe("CORS for the web app", () => {
  it("sends no CORS headers when no origin is configured", async () => {
    const res = await appWith("").request("/v1/me", { headers: { Origin: "https://app.example.com", Authorization: "Bearer x" } });
    expect(res.status).toBe(200);
    expect(res.headers.get("access-control-allow-origin")).toBeNull();
  });

  it("answers a preflight from a listed origin before auth, with the headers the client needs", async () => {
    const res = await appWith("https://app.example.com").request("/v1/me", {
      method: "OPTIONS",
      headers: { Origin: "https://app.example.com", "Access-Control-Request-Method": "GET", "Access-Control-Request-Headers": "authorization,x-skjald-client" },
    });
    expect(res.status).toBe(204);
    expect(res.headers.get("access-control-allow-origin")).toBe("https://app.example.com");
    expect(res.headers.get("access-control-allow-headers")?.toLowerCase()).toContain("authorization");
    expect(res.headers.get("access-control-allow-headers")?.toLowerCase()).toContain("x-skjald-client");
    expect(res.headers.get("access-control-allow-credentials")).toBeNull();
  });

  it("echoes only a listed origin on a real request and exposes the request id", async () => {
    const app = appWith("https://app.example.com, http://localhost:5173");
    const ok = await app.request("/v1/me", { headers: { Origin: "http://localhost:5173", Authorization: "Bearer x" } });
    expect(ok.headers.get("access-control-allow-origin")).toBe("http://localhost:5173");
    expect(ok.headers.get("access-control-expose-headers")).toContain("X-Request-Id");
    const other = await app.request("/v1/me", { headers: { Origin: "https://evil.example", Authorization: "Bearer x" } });
    expect(other.headers.get("access-control-allow-origin")).toBeNull();
  });

  it("refuses a wildcard, a path or a bad value at startup", () => {
    expect(parseOrigins(" https://a.example , http://localhost:5173 ")).toEqual(["https://a.example", "http://localhost:5173"]);
    expect(() => parseOrigins("*")).toThrow(/not an origin/);
    expect(() => parseOrigins("https://a.example/app")).toThrow(/scheme:\/\/host/);
    expect(() => parseOrigins("ftp://a.example")).toThrow(/scheme:\/\/host/);
  });
});
