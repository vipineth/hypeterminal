import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, renameSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const REPO = "vipineth/charting-library";
const COMMIT = "0f953673f9beb161962cfe5319cb55ebe07376e4";
const TARGET = fileURLToPath(new URL("../apps/terminal/public/charting_library", import.meta.url));
const STAGING = `${TARGET}.tmp`;

if (existsSync(TARGET)) {
	console.log("Charting library already present, skipping download.");
	process.exit(0);
}

const token = process.env.CHARTING_LIBRARY_TOKEN;
if (!token) {
	console.error(`CHARTING_LIBRARY_TOKEN is not set. It needs read access to ${REPO}. See "TradingView charts" in README.md.`);
	process.exit(1);
}

const response = await fetch(`https://api.github.com/repos/${REPO}/tarball/${COMMIT}`, {
	headers: { Authorization: `Bearer ${token}`, "User-Agent": "charting-library-fetch" },
});
if (!response.ok) {
	console.error(`Charting library download failed with HTTP ${response.status}. Check that the token can read ${REPO}.`);
	process.exit(1);
}
const archive = Buffer.from(await response.arrayBuffer());

rmSync(STAGING, { recursive: true, force: true });
mkdirSync(STAGING, { recursive: true });
try {
	execFileSync("tar", ["-xzf", "-", "--strip-components=1", "-C", STAGING], { input: archive });
	renameSync(STAGING, TARGET);
} finally {
	rmSync(STAGING, { recursive: true, force: true });
}
console.log(`Charting library ${COMMIT.slice(0, 8)} downloaded.`);
