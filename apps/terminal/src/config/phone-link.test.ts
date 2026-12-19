import { describe, expect, it } from "vitest";
import { LINK_DEVICES, type LinkDevice, linkAgentName } from "@/config/phone-link";

const DEVICES = Object.keys(LINK_DEVICES) as LinkDevice[];
const VALID_UNTIL = 1_767_225_600_000;

describe("link devices", () => {
	it("names each device's agent the way Hyperliquid reads valid_until", () => {
		expect(linkAgentName("phone", VALID_UNTIL)).toBe(`HT Mobile valid_until ${VALID_UNTIL}`);
		expect(linkAgentName("desktop", VALID_UNTIL)).toBe(`HT Desktop valid_until ${VALID_UNTIL}`);
	});

	it("gives every device its own agent name, so linking one never replaces another", () => {
		const names = DEVICES.map((device) => LINK_DEVICES[device].agentName);
		expect(new Set(names).size).toBe(names.length);
	});

	it("keeps agent names within Hyperliquid's 16 char limit and off its reserved name", () => {
		for (const device of DEVICES) {
			const { agentName } = LINK_DEVICES[device];
			expect(agentName.length).toBeLessThanOrEqual(16);
			expect(agentName).not.toBe("Mobile QR");
		}
	});

	it("shows the phone a QR and gives the desktop a link to copy", () => {
		expect(LINK_DEVICES.phone.delivery).toBe("qr");
		expect(LINK_DEVICES.desktop.delivery).toBe("copy");
	});

	it("tells the desktop user where to paste the link and when it stops working", () => {
		const text = LINK_DEVICES.desktop.copy("Jan 1, 2027");
		expect(text.title).toBe("Link desktop app");
		expect(text.instructions).toContain("Connect Wallet, then Web link");
		expect(text.warning).toContain("Jan 1, 2027");
		expect(text.warning).toContain("cannot withdraw");
	});
});
