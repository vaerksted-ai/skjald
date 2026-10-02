import { randomBytes } from "node:crypto";
import type { Config } from "./config.js";

const processDefault = `i-${randomBytes(6).toString("hex")}`;

/** The name this process claims jobs under (jobs.locked_by). INSTANCE_ID, else one random id per process. */
export function instanceIdOf(cfg: Pick<Config, "INSTANCE_ID">): string {
  return cfg.INSTANCE_ID ?? processDefault;
}
