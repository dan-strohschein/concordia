// The e2e engines' shared DDC: entries are named by their key's blake3 (shader keys hash every
// source file), so a shared cache never serves a stale result.
import { copyFileSync, existsSync, mkdirSync, readdirSync, renameSync } from "node:fs";
import { join } from "node:path";

const ENTRY = /^[0-9a-f]{64}$/;

/** Copies `from`'s finished file entries (directory entries stay per engine) that `to` lacks into `to`, each through a temp file and a rename. */
export function mergeDdc(from: string, to: string): void {
  if (!existsSync(from)) return;
  for (const shard of readdirSync(from, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    for (const entry of readdirSync(join(from, shard.name), { withFileTypes: true })) {
      const name = entry.name;
      const target = join(to, shard.name, name);
      if (!entry.isFile() || !ENTRY.test(name) || existsSync(target)) continue;
      mkdirSync(join(to, shard.name), { recursive: true });
      const temp = `${target}.tmp${process.pid}`;
      copyFileSync(join(from, shard.name, name), temp);
      renameSync(temp, target);
    }
  }
}
