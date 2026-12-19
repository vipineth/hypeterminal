import { Alert, AlertGlobal, Autocomplete, Combobox, Pagination, Tag, TextLink } from "@hypeterminal/ui";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

it("renders nullable multi-selects with no selection", () => {
	for (const Field of [Autocomplete, Combobox]) {
		const html = renderToStaticMarkup(<Field label="Market" options={["BTC", "ETH"]} multiple value={null} />);
		expect(html).toContain('role="combobox"');
		expect(html).not.toContain('aria-label="Remove');
	}
});

it("keeps alert dismissal and pagination from submitting the surrounding form", () => {
	const onAction = vi.fn();
	const html = renderToStaticMarkup(
		<form>
			<Alert onClose={onAction}>Warning</Alert>
			<AlertGlobal onClose={onAction}>Notice</AlertGlobal>
			<Pagination currentPage={2} totalPages={3} onPageChange={onAction} />
			<Pagination variant="mobile" currentPage={2} totalPages={3} onPageChange={onAction} />
		</form>,
	);
	const buttons = html.match(/<button\b[^>]*>/g) ?? [];
	expect(buttons).toHaveLength(9);
	for (const button of buttons) expect(button).toContain('type="button"');
});

it("removes the destination and disables dismissal for disabled controls", () => {
	const html = renderToStaticMarkup(
		<>
			<TextLink disabled href="/markets">
				Markets
			</TextLink>
			<Tag disabled onDismiss={vi.fn()}>
				BTC
			</Tag>
		</>,
	);
	expect(html).not.toContain('href="/markets"');
	expect(html).toMatch(/<button\b[^>]* disabled=""/);
});
