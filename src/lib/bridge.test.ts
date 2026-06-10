import { describe, expect, it } from "vitest";
import { isTrustedCaptureMessage } from "./bridge";

// Opaque stand-ins for window identities — the predicate only does `===`
// identity and string equality, so plain objects model the real `Window`s
// faithfully without a DOM.
const wrapper = {} as unknown as Window;
const sco = {} as unknown as Window; // a DIFFERENT window, same content origin
const CONTENT = "content://localhost";

describe("isTrustedCaptureMessage (LCH-02 verdict-forgery gate)", () => {
  it("accepts the wrapper window posting from the content origin", () => {
    expect(isTrustedCaptureMessage(wrapper, CONTENT, wrapper, CONTENT)).toBe(true);
  });

  it("rejects a DIFFERENT window on the SAME origin — the forgery case", () => {
    // A nested hostile SCO shares the content origin, so the origin check alone
    // passes; only the source-pin stops it forging events into the verdict.
    expect(isTrustedCaptureMessage(sco, CONTENT, wrapper, CONTENT)).toBe(false);
  });

  it("rejects the right window from the wrong origin", () => {
    expect(isTrustedCaptureMessage(wrapper, "https://evil.example", wrapper, CONTENT)).toBe(false);
  });

  it("rejects a prefix/look-alike origin (exact equality, never startsWith)", () => {
    expect(isTrustedCaptureMessage(wrapper, "content://localhost.evil.com", wrapper, CONTENT)).toBe(false);
    expect(isTrustedCaptureMessage(wrapper, "content://localhostX", wrapper, CONTENT)).toBe(false);
  });

  it("rejects everything before the stage is mounted or the origin resolved", () => {
    expect(isTrustedCaptureMessage(wrapper, CONTENT, null, CONTENT)).toBe(false);
    expect(isTrustedCaptureMessage(wrapper, CONTENT, undefined, CONTENT)).toBe(false);
    expect(isTrustedCaptureMessage(wrapper, CONTENT, wrapper, null)).toBe(false);
  });

  it("rejects a null source (e.g. a closed frame)", () => {
    expect(isTrustedCaptureMessage(null, CONTENT, wrapper, CONTENT)).toBe(false);
  });
});
