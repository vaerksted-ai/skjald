# Enterprise contracts (organizations)

A flat contract: one organization, one or more email domains, one monthly word **pool** shared by every member. No seats, no invites, no SSO. The customer is invoiced outside the app and the stores.

## How it works

- Tables: `organizations` (name, `pool_words`, `contract_start`, `contract_end`, `status`, `note`) and `organization_domains` (one row per domain, a domain belongs to one organization). Migration 204.
- A person is a member when the **verified** email on their account has a domain listed for an organization whose contract is live: `status = 'active'`, `contract_start <= now`, `contract_end` empty or in the future. Domains match exactly (`sub.acme.com` and `acme.com.evil.com` do not match `acme.com`).
- `standing()` in `src/tiers.ts` is the one place the rule lives. For a member it returns the Enterprise tier with `limitWords = pool_words`, `usedWords` summed over every account on the organization's domains for the current UTC calendar month, and in-flight reservations summed the same way.
- Outside a live contract (ended, suspended, never existed) members fall back to their own subscription or the trial. Nothing is deleted.
- `ENTERPRISE_EMAIL_DOMAINS` (env) still works as a per-account fallback for domains with no organization row. A database contract wins over it.
- `GET /v1/me` returns `organization: { name, contractEnd, billedBy: "organization" }` for members, otherwise `null`. The app shows "<name> · billed by your organisation" and offers nothing to buy, upgrade or cancel.

## Runbook

All commands need `DATABASE_URL` and run from `cloud/`:

```bash
# Start a contract (domains comma-separated, words per month for the whole organization)
pnpm tsx scripts/org.ts create --name "Acme" --domains acme.com,acme.dk --words 20000000 \
  --start 2026-12-01 --end 2027-12-01 --note "INV-1042"

pnpm tsx scripts/org.ts list

# Change it
pnpm tsx scripts/org.ts set <org-id> --words 30000000
pnpm tsx scripts/org.ts set <org-id> --end 2028-12-01        # or --end none
pnpm tsx scripts/org.ts set <org-id> --add-domain acme.se --remove-domain acme.dk

# Stop / restart access (e.g. unpaid invoice)
pnpm tsx scripts/org.ts suspend <org-id>
pnpm tsx scripts/org.ts resume <org-id>

# What to invoice against: words per member for a UTC month
pnpm tsx scripts/org.ts usage <org-id> --month 2026-11
```

Changes take effect on the member's next request; no deploy.

## Limits and open points

- Membership is by email domain, so it relies on the email being verified. Email-code sign-in is. Sign in with Apple with a private-relay address will not match a domain; that person stays on the trial or their own plan.
- At the pool limit new jobs get `402 quota_exceeded` ("longer than the words you have left this period"). There is no soft limit, alert or overage billing. Check `usage` before the end of a month for large customers.
- Invoicing is manual (the `usage` output plus `note` for your invoice number). Nothing creates a Stripe invoice.
- There is no per-member cap and no customer-facing usage page. One member can use the whole pool.
- The pool resets on the UTC calendar month, not on the contract anniversary.
- Contract changes are not audited beyond `note`; keep the paper contract as the record.
