import { createHash, createPublicKey, verify } from "node:crypto";
import { readFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ED25519_SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");
const PUBLIC_KEY_ALGORITHM = "Ed";
const PREHASHED_SIGNATURE_ALGORITHM = "ED";
const LEGACY_SIGNATURE_ALGORITHM = "Ed";
const TRUSTED_COMMENT_PREFIX = "trusted comment: ";

function decodeBase64(value, label) {
  const compact = value.replace(/\s+/g, "");
  if (
    compact.length === 0 ||
    compact.length % 4 !== 0 ||
    !/^[A-Za-z0-9+/]+={0,2}$/.test(compact)
  ) {
    throw new Error(`${label} contains invalid base64 data`);
  }
  return Buffer.from(compact, "base64");
}

function decodeMinisignContainer(value, label) {
  const trimmed = value.trim();
  if (trimmed.startsWith("untrusted comment:")) {
    return trimmed;
  }

  const decoded = decodeBase64(trimmed, label).toString("utf8").trim();
  if (!decoded.startsWith("untrusted comment:")) {
    throw new Error(`${label} is not a minisign text or Tauri base64 envelope`);
  }
  return decoded;
}

function parseUpdaterPublicKey(encodedPublicKey) {
  const lines = decodeMinisignContainer(encodedPublicKey, "updater public key").split(/\r?\n/);
  if (lines.length !== 2) {
    throw new Error("updater public key must contain exactly two lines");
  }

  const raw = decodeBase64(lines[1], "updater public key");
  if (raw.length !== 42) {
    throw new Error(`updater public key must be 42 bytes, got ${raw.length}`);
  }

  const algorithm = raw.subarray(0, 2).toString("ascii");
  if (algorithm !== PUBLIC_KEY_ALGORITHM) {
    throw new Error(`unsupported updater public key algorithm: ${algorithm}`);
  }

  const keyId = raw.subarray(2, 10);
  const publicKey = createPublicKey({
    key: Buffer.concat([ED25519_SPKI_PREFIX, raw.subarray(10)]),
    format: "der",
    type: "spki",
  });

  return { keyId, publicKey };
}

function parseSignature(encodedSignature) {
  const lines = decodeMinisignContainer(encodedSignature, "updater signature").split(/\r?\n/);
  if (lines.length !== 4) {
    throw new Error("updater signature must contain exactly four lines");
  }
  if (!lines[2].startsWith(TRUSTED_COMMENT_PREFIX)) {
    throw new Error("updater signature is missing a trusted comment");
  }

  const raw = decodeBase64(lines[1], "updater signature");
  if (raw.length !== 74) {
    throw new Error(`updater signature payload must be 74 bytes, got ${raw.length}`);
  }

  const algorithm = raw.subarray(0, 2).toString("ascii");
  if (algorithm !== PREHASHED_SIGNATURE_ALGORITHM && algorithm !== LEGACY_SIGNATURE_ALGORITHM) {
    throw new Error(`unsupported updater signature algorithm: ${algorithm}`);
  }

  const globalSignature = decodeBase64(lines[3], "updater global signature");
  if (globalSignature.length !== 64) {
    throw new Error(
      `updater global signature must be 64 bytes, got ${globalSignature.length}`,
    );
  }

  return {
    algorithm,
    keyId: raw.subarray(2, 10),
    signature: raw.subarray(10),
    globalSignature,
    trustedComment: lines[2].slice(TRUSTED_COMMENT_PREFIX.length),
  };
}

function signedVersionFromTrustedComment(trustedComment) {
  const field = trustedComment.split("\t").find((item) => item.startsWith("version:"));
  if (!field) {
    return null;
  }
  return field.slice("version:".length);
}

function normalizeVersion(version) {
  return version.trim().replace(/^v/, "");
}

export function verifyUpdaterSignatureData({
  artifact,
  publicKey,
  signature,
  expectedVersion = null,
}) {
  if (!Buffer.isBuffer(artifact)) {
    throw new TypeError("artifact must be a Buffer");
  }

  const parsedKey = parseUpdaterPublicKey(publicKey);
  const parsedSignature = parseSignature(signature);

  if (!parsedKey.keyId.equals(parsedSignature.keyId)) {
    throw new Error(
      `updater signature key id ${parsedSignature.keyId.toString("hex")} does not match ` +
        `embedded key id ${parsedKey.keyId.toString("hex")}`,
    );
  }

  const prehashed = parsedSignature.algorithm === PREHASHED_SIGNATURE_ALGORITHM;
  const signedPayload = prehashed
    ? createHash("blake2b512").update(artifact).digest()
    : artifact;

  if (!verify(null, signedPayload, parsedKey.publicKey, parsedSignature.signature)) {
    throw new Error("updater signature does not match the artifact");
  }

  const globalMessage = Buffer.concat([
    parsedSignature.signature,
    Buffer.from(parsedSignature.trustedComment, "utf8"),
  ]);
  if (!verify(null, globalMessage, parsedKey.publicKey, parsedSignature.globalSignature)) {
    throw new Error("updater trusted comment global signature is invalid");
  }

  const signedVersion = signedVersionFromTrustedComment(parsedSignature.trustedComment);
  if (expectedVersion !== null) {
    if (signedVersion === null) {
      throw new Error("updater signature does not contain a signed version");
    }
    if (normalizeVersion(signedVersion) !== normalizeVersion(expectedVersion)) {
      throw new Error(
        `updater signature was created for version ${signedVersion}, expected ${expectedVersion}`,
      );
    }
  }

  return {
    keyId: parsedKey.keyId.toString("hex"),
    signedVersion,
    prehashed,
  };
}

export async function verifyUpdaterSignature({
  artifactPath,
  signaturePath,
  configPath,
  expectedVersion = null,
}) {
  const [artifact, encodedSignature, configText] = await Promise.all([
    readFile(resolve(artifactPath)),
    readFile(resolve(signaturePath), "utf8"),
    readFile(resolve(configPath), "utf8"),
  ]);

  const config = JSON.parse(configText);
  const publicKey = config?.plugins?.updater?.pubkey;
  if (typeof publicKey !== "string" || publicKey.trim().length === 0) {
    throw new Error("Tauri configuration does not contain plugins.updater.pubkey");
  }

  const result = verifyUpdaterSignatureData({
    artifact,
    publicKey,
    signature: encodedSignature,
    expectedVersion,
  });
  if (config?.plugins?.updater?.requireSignedVersion === true && result.signedVersion === null) {
    throw new Error(
      "Tauri configuration requires a signed version, but the updater signature does not contain one",
    );
  }
  return result;
}

function usage() {
  return [
    "Usage:",
    "  node scripts/verify-updater-signature.mjs --file <artifact> --signature <signature>",
    "    [--config <tauri.conf.json>] [--expected-version <version>]",
  ].join("\n");
}

function parseArguments(args) {
  const options = {
    file: null,
    signature: null,
    config: null,
    expectedVersion: null,
    help: false,
  };

  for (let index = 0; index < args.length; index += 1) {
    const argument = args[index];
    if (argument === "--help" || argument === "-h") {
      options.help = true;
      continue;
    }

    const value = args[index + 1];
    if (
      argument !== "--file" &&
      argument !== "--signature" &&
      argument !== "--config" &&
      argument !== "--expected-version"
    ) {
      throw new Error(`unknown argument: ${argument}`);
    }
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`missing value for ${argument}`);
    }
    index += 1;

    if (argument === "--file") {
      options.file = value;
    } else if (argument === "--signature") {
      options.signature = value;
    } else if (argument === "--config") {
      options.config = value;
    } else {
      options.expectedVersion = value;
    }
  }

  return options;
}

async function main() {
  try {
    const options = parseArguments(process.argv.slice(2));
    if (options.help) {
      console.log(usage());
      return;
    }
    if (!options.file || !options.signature) {
      throw new Error("--file and --signature are required");
    }

    const scriptDirectory = dirname(fileURLToPath(import.meta.url));
    const configPath =
      options.config ?? join(scriptDirectory, "..", "src-tauri", "tauri.conf.json");
    const result = await verifyUpdaterSignature({
      artifactPath: options.file,
      signaturePath: options.signature,
      configPath,
      expectedVersion: options.expectedVersion,
    });

    const versionLabel = result.signedVersion ?? "not encoded";
    console.log(
      `Updater signature valid: keyId=${result.keyId}, signedVersion=${versionLabel}, ` +
        `mode=${result.prehashed ? "prehashed" : "legacy"}.`,
    );
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    console.error(`Updater signature verification failed: ${message}`);
    process.exitCode = 1;
  }
}

const modulePath = resolve(fileURLToPath(import.meta.url));
const invokedPath = process.argv[1] ? resolve(process.argv[1]) : "";
if (modulePath === invokedPath) {
  await main();
}
