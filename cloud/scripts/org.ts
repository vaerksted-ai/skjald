// Manage enterprise contracts (organizations). Needs DATABASE_URL. Run with: pnpm tsx scripts/org.ts <command>
//   create  --name "Acme" --domains acme.com,acme.dk --words 20000000 [--start 2026-12-01] [--end 2027-12-01] [--note "INV-1042"]
//   list
//   set     <org-id> [--words N] [--end DATE|none] [--add-domain d] [--remove-domain d] [--note text]
//   suspend <org-id> | resume <org-id>
//   usage   <org-id> [--month 2026-11]
import { createPool } from "../src/db.js";

const [cmd, ...rest] = process.argv.slice(2);
const flags: Record<string, string> = {};
const pos: string[] = [];
for (let i = 0; i < rest.length; i++) (rest[i]!.startsWith("--") ? (flags[rest[i]!.slice(2)] = rest[++i] ?? "") : pos.push(rest[i]!));
const url = process.env.DATABASE_URL;
if (!url || !cmd) {
  console.error("Usage: DATABASE_URL=... tsx scripts/org.ts create|list|set|suspend|resume|usage (see the header of this file)");
  process.exit(2);
}
const pool = createPool(url);
const domains = (s: string) => s.split(",").map((d) => d.trim().toLowerCase().replace(/^@/, "")).filter(Boolean);
const needOrg = () => pos[0] ?? (console.error("Give the organization id"), process.exit(2));

try {
  if (cmd === "create") {
    if (!flags.name || !flags.domains || !flags.words) throw new Error("--name, --domains and --words are required");
    const ds = domains(flags.domains);
    const c = await pool.connect();
    try {
      await c.query("BEGIN");
      const o = await c.query("INSERT INTO organizations (name, pool_words, contract_start, contract_end, note) VALUES ($1,$2,COALESCE($3::timestamptz, now()),$4,$5) RETURNING id", [flags.name, Number(flags.words), flags.start || null, flags.end || null, flags.note ?? null]);
      for (const d of ds) await c.query("INSERT INTO organization_domains (domain, org_id) VALUES ($1,$2)", [d, o.rows[0].id]);
      await c.query("COMMIT");
      console.log(`created ${o.rows[0].id}`);
    } catch (e) {
      await c.query("ROLLBACK");
      throw e;
    } finally {
      c.release();
    }
  } else if (cmd === "list") {
    const { rows } = await pool.query(`SELECT o.id, o.name, o.status, o.pool_words, o.contract_start, o.contract_end, o.note, array_agg(d.domain ORDER BY d.domain) AS domains
      FROM organizations o LEFT JOIN organization_domains d ON d.org_id = o.id GROUP BY o.id ORDER BY o.created_at`);
    console.table(rows.map((r) => ({ id: r.id, name: r.name, status: r.status, words: r.pool_words, start: r.contract_start?.toISOString().slice(0, 10), end: r.contract_end?.toISOString().slice(0, 10) ?? "-", domains: r.domains.join(","), note: r.note })));
  } else if (cmd === "set") {
    const id = needOrg();
    if (flags.words) await pool.query("UPDATE organizations SET pool_words = $2 WHERE id = $1", [id, Number(flags.words)]);
    if (flags.end) await pool.query("UPDATE organizations SET contract_end = $2 WHERE id = $1", [id, flags.end === "none" ? null : flags.end]);
    if (flags.note !== undefined) await pool.query("UPDATE organizations SET note = $2 WHERE id = $1", [id, flags.note]);
    for (const d of domains(flags["add-domain"] ?? "")) await pool.query("INSERT INTO organization_domains (domain, org_id) VALUES ($1,$2)", [d, id]);
    for (const d of domains(flags["remove-domain"] ?? "")) await pool.query("DELETE FROM organization_domains WHERE domain = $1 AND org_id = $2", [d, id]);
    console.log("updated");
  } else if (cmd === "suspend" || cmd === "resume") {
    const r = await pool.query("UPDATE organizations SET status = $2 WHERE id = $1", [needOrg(), cmd === "suspend" ? "suspended" : "active"]);
    console.log(r.rowCount ? cmd + "d" : "no such organization");
  } else if (cmd === "usage") {
    // What to invoice against: words per member per month, from the usage ledger.
    const month = flags.month ?? new Date().toISOString().slice(0, 7);
    const { rows } = await pool.query(
      `SELECT a.email, COALESCE(sum(u.words),0)::bigint AS words, count(u.job_id) AS jobs
       FROM organization_domains d JOIN accounts a ON lower(split_part(a.email,'@',2)) = d.domain
       LEFT JOIN usage_words u ON u.account_id = a.id AND to_char(u.counted_at AT TIME ZONE 'UTC','YYYY-MM') = $2
       WHERE d.org_id = $1 GROUP BY a.email ORDER BY words DESC`,
      [needOrg(), month],
    );
    console.table(rows);
    console.log(`${month} total words: ${rows.reduce((n, r) => n + Number(r.words), 0)}`);
  } else throw new Error(`unknown command ${cmd}`);
} catch (e) {
  console.error((e as Error).message);
  process.exitCode = 1;
} finally {
  await pool.end();
}
