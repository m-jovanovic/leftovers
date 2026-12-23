// Builds the scanner and puts it where Tauri looks for sidecars:
// src-tauri/binaries/leftovers-<target triple>[.exe]
//
// Tauri runs this before dev and build. By hand it makes a debug build for this
// machine; pass --release for a release build.

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const UNIVERSAL_MAC = "universal-apple-darwin";

const app = dirname(dirname(fileURLToPath(import.meta.url)));
const manifest = join(dirname(app), "Cargo.toml");
const binaries = join(app, "src-tauri", "binaries");

const host = /^host: (.+)$/m.exec(run("rustc", ["-vV"]))[1].trim();
const target = process.env.TAURI_ENV_TARGET_TRIPLE || host;
const release = process.env.TAURI_ENV_TARGET_TRIPLE
  ? process.env.TAURI_ENV_DEBUG !== "true"
  : process.argv.includes("--release");

mkdirSync(binaries, { recursive: true });

if (target === UNIVERSAL_MAC) {
  // Tauri compiles the app once per architecture, then bundles the joined file.
  const parts = ["aarch64-apple-darwin", "x86_64-apple-darwin"].map((triple) =>
    install(build(triple), triple),
  );
  run("lipo", ["-create", "-output", sidecar(target), ...parts]);
} else {
  install(build(target), target);
}
console.log(`Scanner ready: ${sidecar(target)}`);

/** Compiles the scanner and returns the path of the program. */
function build(triple) {
  const args = ["build", "--locked", "--manifest-path", manifest, "--package", "leftovers"];
  args.push("--bin", "leftovers", "--message-format", "json-render-diagnostics");
  if (release) args.push("--release");
  // Without --target, cargo reuses what `cargo test` already built.
  if (triple !== host) args.push("--target", triple);

  const built = run("cargo", args)
    .split("\n")
    .filter((line) => line.startsWith("{"))
    .map((line) => JSON.parse(line))
    .find((message) => message.reason === "compiler-artifact" && message.executable);
  if (!built) throw new Error("cargo did not report where it put the scanner");
  return built.executable;
}

/** Copies only when something changed, so cargo does not rebuild the app for nothing. */
function install(program, triple) {
  const destination = sidecar(triple);
  if (!existsSync(destination) || !readFileSync(program).equals(readFileSync(destination))) {
    // A new file, not new content: macOS remembers signatures per file.
    rmSync(destination, { force: true });
    copyFileSync(program, destination);
  }
  return destination;
}

function sidecar(triple) {
  return join(binaries, `leftovers-${triple}${triple.includes("windows") ? ".exe" : ""}`);
}

function run(program, args) {
  return execFileSync(program, args, {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
    stdio: ["ignore", "pipe", "inherit"],
  });
}
