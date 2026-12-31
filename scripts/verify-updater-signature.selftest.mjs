import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import test from "node:test";
import { verifyUpdaterSignatureData } from "./verify-updater-signature.mjs";

function createFixture({ version = "1.3.1" } = {}) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const exportedPublicKey = publicKey.export({ format: "der", type: "spki" });
  const rawPublicKey = exportedPublicKey.subarray(-32);
  const keyId = randomBytes(8);
  const artifact = Buffer.from("LUMEN updater recovery drill");
  const trustedFields = ["timestamp:1798697879", "file:recovery-drill.bin"];
  if (version !== null) {
    trustedFields.push(`version:${version}`);
  }
  const trustedComment = trustedFields.join("\t");

  const publicKeyPayload = Buffer.concat([
    Buffer.from("Ed", "ascii"),
    keyId,
    rawPublicKey,
  ]);
  const publicKeyText = [
    `untrusted comment: minisign public key: ${keyId.toString("hex").toUpperCase()}`,
    publicKeyPayload.toString("base64"),
    "",
  ].join("\n");

  const artifactDigest = createHash("blake2b512").update(artifact).digest();
  const signature = sign(null, artifactDigest, privateKey);
  const globalSignature = sign(
    null,
    Buffer.concat([signature, Buffer.from(trustedComment, "utf8")]),
    privateKey,
  );
  const signaturePayload = Buffer.concat([
    Buffer.from("ED", "ascii"),
    keyId,
    signature,
  ]);
  const signatureText = [
    "untrusted comment: signature from tauri secret key",
    signaturePayload.toString("base64"),
    `trusted comment: ${trustedComment}`,
    globalSignature.toString("base64"),
    "",
  ].join("\n");

  return {
    artifact,
    publicKey: Buffer.from(publicKeyText, "utf8").toString("base64"),
    signature: Buffer.from(signatureText, "utf8").toString("base64"),
    publicKeyText,
    signatureText,
    keyId: keyId.toString("hex"),
  };
}

test("verifies a prehashed Tauri updater signature and signed version", () => {
  const fixture = createFixture();

  const result = verifyUpdaterSignatureData({
    artifact: fixture.artifact,
    publicKey: fixture.publicKey,
    signature: fixture.signature,
    expectedVersion: "1.3.1",
  });

  assert.deepEqual(result, {
    keyId: fixture.keyId,
    signedVersion: "1.3.1",
    prehashed: true,
  });
});

test("rejects a modified artifact", () => {
  const fixture = createFixture();

  assert.throws(
    () =>
      verifyUpdaterSignatureData({
        artifact: Buffer.from("modified artifact"),
        publicKey: fixture.publicKey,
        signature: fixture.signature,
      }),
    /does not match the artifact/,
  );
});

test("rejects a different signing key", () => {
  const fixture = createFixture();
  const otherFixture = createFixture();

  assert.throws(
    () =>
      verifyUpdaterSignatureData({
        artifact: fixture.artifact,
        publicKey: otherFixture.publicKey,
        signature: fixture.signature,
      }),
    /key id .* does not match/,
  );
});

test("rejects a signed version mismatch", () => {
  const fixture = createFixture();

  assert.throws(
    () =>
      verifyUpdaterSignatureData({
        artifact: fixture.artifact,
        publicKey: fixture.publicKey,
        signature: fixture.signature,
        expectedVersion: "1.3.2",
      }),
    /created for version 1\.3\.1, expected 1\.3\.2/,
  );
});

test("rejects a missing signed version when an expected version is required", () => {
  const fixture = createFixture({ version: null });

  assert.throws(
    () =>
      verifyUpdaterSignatureData({
        artifact: fixture.artifact,
        publicKey: fixture.publicKey,
        signature: fixture.signature,
        expectedVersion: "1.3.1",
      }),
    /does not contain a signed version/,
  );
});

test("rejects a tampered trusted comment without a matching global signature", () => {
  const fixture = createFixture();
  const tamperedText = fixture.signatureText.replace("version:1.3.1", "version:9.9.9");

  assert.throws(
    () =>
      verifyUpdaterSignatureData({
        artifact: fixture.artifact,
        publicKey: fixture.publicKey,
        signature: Buffer.from(tamperedText, "utf8").toString("base64"),
      }),
    /trusted comment global signature is invalid/,
  );
});
