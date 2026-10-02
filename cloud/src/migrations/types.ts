export interface Migration {
  /** Unique, ever increasing within the agent's range (see src/db.ts). Never reuse or edit a shipped one. */
  version: number;
  name: string;
  sql: string;
}
