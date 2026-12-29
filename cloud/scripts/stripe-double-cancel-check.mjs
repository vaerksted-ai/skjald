// Checks one assumption of cloud/src/stripe.ts (cancelPaidSubscriptions, PR 453): that Stripe answers 404
// when a subscription that is already cancelled is cancelled a second time. The webhook treats 404 as
// "done"; any other status makes the event fail loud so Stripe retries it.
//
// Test mode only. The script creates a test customer, product and subscription, cancels the subscription
// twice, prints both statuses, and deletes what it made.
//
//   STRIPE_TEST_KEY=sk_test_... node cloud/scripts/stripe-double-cancel-check.mjs
//
// The key can also be the first argument, but an argument stays in shell history; prefer the variable.
// A key that does not start with sk_test_ or rk_test_ is refused, a live key above all. No dependencies:
// Node 18 or newer. STRIPE_API_BASE exists only so the script itself can be tried against a local fake.

const key = process.env.STRIPE_TEST_KEY || process.argv[2] || "";
const BASE = process.env.STRIPE_API_BASE || "https://api.stripe.com";

if (!/^(sk|rk)_test_/.test(key)) {
	console.error(
		key.startsWith("sk_live_") || key.startsWith("rk_live_")
			? "Refusing to run: this is a LIVE key. Use a test-mode key (sk_test_...)."
			: "Give a Stripe test-mode key: STRIPE_TEST_KEY=sk_test_... node cloud/scripts/stripe-double-cancel-check.mjs",
	);
	process.exit(2);
}

async function call(method, path, form) {
	const res = await fetch(`${BASE}${path}`, {
		method,
		headers: {
			Authorization: `Bearer ${key}`,
			...(form ? { "Content-Type": "application/x-www-form-urlencoded" } : {}),
		},
		body: form ? new URLSearchParams(form).toString() : undefined,
	});
	const text = await res.text();
	let body;
	try {
		body = JSON.parse(text);
	} catch {
		body = text;
	}
	return { status: res.status, body };
}

async function must(label, method, path, form) {
	const r = await call(method, path, form);
	if (r.status !== 200) {
		console.error(`FAILED at "${label}": HTTP ${r.status}\n${JSON.stringify(r.body)}`);
		throw new Error(label);
	}
	return r.body;
}

let customerId;
let productId;
let exitCode = 1;
try {
	const customer = await must("create customer", "POST", "/v1/customers", { name: "Skjald double-cancel check" });
	customerId = customer.id;
	// A test card that always works, so the subscription is really active.
	const pm = await must("attach test card", "POST", "/v1/payment_methods/pm_card_visa/attach", { customer: customerId });
	await must("set default card", "POST", `/v1/customers/${customerId}`, {
		"invoice_settings[default_payment_method]": pm.id,
	});
	const product = await must("create product", "POST", "/v1/products", { name: "Skjald double-cancel check" });
	productId = product.id;
	const sub = await must("create subscription", "POST", "/v1/subscriptions", {
		customer: customerId,
		"items[0][price_data][product]": productId,
		"items[0][price_data][currency]": "usd",
		"items[0][price_data][unit_amount]": "100",
		"items[0][price_data][recurring][interval]": "month",
	});
	console.log(`Created test subscription ${sub.id} (status ${sub.status}).`);

	const first = await call("DELETE", `/v1/subscriptions/${sub.id}`);
	console.log(`First cancel:  HTTP ${first.status}${first.status === 200 ? ` (status ${first.body.status})` : ""}`);
	if (first.status !== 200) {
		console.log(`FAIL: the first cancel should be 200.\n${JSON.stringify(first.body)}`);
	} else {
		const second = await call("DELETE", `/v1/subscriptions/${sub.id}`);
		console.log(`Second cancel: HTTP ${second.status}`);
		if (second.status === 404) {
			console.log("PASS: the second cancel is 404, which is what the webhook treats as already done.");
			exitCode = 0;
		} else {
			console.log(
				`FAIL: expected 404, got ${second.status}. Send this whole output back.\n${JSON.stringify(second.body)}`,
			);
		}
	}
} catch (e) {
	console.error(`Stopped early (${e.message}). Nothing above is a verdict.`);
	exitCode = 1;
} finally {
	// Deleting the customer also removes its subscription; the product is only archived (Stripe will not delete one with prices).
	if (customerId) {
		const r = await call("DELETE", `/v1/customers/${customerId}`).catch((e) => ({ status: `error ${e.message}` }));
		console.log(`Cleanup: customer delete HTTP ${r.status}`);
	}
	if (productId) {
		const r = await call("POST", `/v1/products/${productId}`, { active: "false" }).catch((e) => ({
			status: `error ${e.message}`,
		}));
		console.log(`Cleanup: product archive HTTP ${r.status}`);
	}
}
process.exit(exitCode);
