// Runs gen-vectors.ts through the web app's own Vite pipeline (the `@/` alias and the lingui macro
// transform), so the golden vectors come from the exact TS code the app ships.
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const scripts = dirname(fileURLToPath(import.meta.url));
const terminal = resolve(scripts, "../../terminal");
const fromTerminal = createRequire(resolve(terminal, "package.json"));
const importFromTerminal = (name) => import(pathToFileURL(fromTerminal.resolve(name)).href);

const { createServer, createServerModuleRunner } = await importFromTerminal("vite");
const { lingui } = await importFromTerminal("@lingui/vite-plugin");

const server = await createServer({
	configFile: false,
	root: terminal,
	logLevel: "error",
	appType: "custom",
	server: { middlewareMode: true, hmr: false, ws: false },
	resolve: { alias: { "@": resolve(terminal, "src") } },
	plugins: [
		lingui({ macroTransform: true, configPath: resolve(terminal, "lingui.config.ts") }),
		{
			// Bare imports in these scripts (the SDK, viem) resolve to the exact copies the terminal uses.
			name: "resolve-like-the-terminal",
			enforce: "pre",
			resolveId(source, importer, options) {
				if (!importer?.startsWith(scripts) || /^[./]|^@\/|^node:/.test(source)) return null;
				return this.resolve(source, resolve(terminal, "package.json"), { ...options, skipSelf: true });
			},
		},
	],
});
try {
	const runner = createServerModuleRunner(server.environments.ssr, { hmr: false });
	const generator = await runner.import(resolve(scripts, "gen-vectors.ts"));
	await generator.main(resolve(scripts, "../fixtures/vectors"));
	await runner.close();
} finally {
	await server.close();
}
