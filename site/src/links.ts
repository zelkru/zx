import { readFileSync } from "node:fs";

export const repo = "https://github.com/zelkru/zx";
const latest = `${repo}/releases/latest/download`;
export const setup = `${latest}/zx-setup.exe`;
export const portable = `${latest}/zx.exe`;
export const version = readFileSync("../Cargo.toml", "utf8").match(/^version = "(.+)"/m)?.[1];
