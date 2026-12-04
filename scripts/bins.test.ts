// bun test scripts/bins.test.ts: the release's checks of the CLI tarball (scripts/bins.ts), offline.
import { expect, test } from "bun:test";
import { checkIntegrity, cliVersion, tgzFile } from "./bins";

/** A .tgz with these files, as npm pack writes them (ustar, 512-byte blocks). */
function tgz(files: Record<string, string>): Uint8Array {
  const blocks: Uint8Array[] = [];
  for (const [name, body] of Object.entries(files)) {
    const data = new TextEncoder().encode(body);
    const h = new Uint8Array(512);
    h.set(new TextEncoder().encode(name), 0);
    h.set(new TextEncoder().encode(data.length.toString(8).padStart(11, "0")), 124);
    h[156] = 48; // "0": a file
    h.set(new TextEncoder().encode("ustar\0"), 257);
    blocks.push(h, new Uint8Array(Math.ceil(data.length / 512) * 512));
    blocks[blocks.length - 1]!.set(data);
  }
  blocks.push(new Uint8Array(1024));
  const tar = new Uint8Array(blocks.reduce((n, b) => n + b.length, 0));
  let at = 0;
  for (const b of blocks) (tar.set(b, at), (at += b.length));
  return Bun.gzipSync(tar);
}

test("tgzFile finds package/cli.mjs among the package's files", () => {
  const t = tgz({ "package/package.json": "{}", "package/cli.mjs": 'const VERSION = "1.2.3";\n'.repeat(40) });
  expect(new TextDecoder().decode(tgzFile(t, "package/cli.mjs"))).toBe('const VERSION = "1.2.3";\n'.repeat(40));
  expect(tgzFile(t, "package/other.js")).toBeUndefined();
});

test("checkIntegrity takes npm's sha512 and refuses other bytes", () => {
  const bytes = new TextEncoder().encode("the tarball");
  const sri = `sha512-${new Bun.CryptoHasher("sha512").update(bytes).digest("base64")}`;
  expect(() => checkIntegrity(bytes, sri, "x")).not.toThrow();
  expect(() => checkIntegrity(new TextEncoder().encode("another"), sri, "x")).toThrow(/sha512/);
  expect(() => checkIntegrity(bytes, "sha1-abc", "x")).toThrow(/no sha512/);
});

test("cliVersion keeps an x.y.z and refuses anything else", async () => {
  expect(await cliVersion("1.10.42")).toBe("1.10.42");
  await expect(cliVersion("latest")).rejects.toThrow(/not x.y.z/);
});
