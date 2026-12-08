// Run the app in demo mode (`CRACKER_DEMO`) with dummy accounts from a JSON
// file, for UI testing and product screenshots. Works on Linux and Windows.
// Usage: npm run demo [-- path/to/file.json]   (default: demo/two-accounts.json)
// Quit any running cracker first: a second instance just shows the first one.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const file = resolve(process.argv[2] ?? resolve(root, "demo/two-accounts.json"));
if (!existsSync(file)) {
  console.error(`demo file not found: ${file}`);
  process.exit(1);
}

console.log(`demo mode: ${file}`);
const child = spawn("npm", ["run", "tauri", "dev"], {
  cwd: root,
  stdio: "inherit",
  shell: true,
  env: { ...process.env, CRACKER_DEMO: file },
});
child.on("exit", (code) => process.exit(code ?? 0));
