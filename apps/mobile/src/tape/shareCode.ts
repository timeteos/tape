/** An invitation's code: 12 characters, shown in groups of four (ADR 0019). */
const LENGTH = 12;

/** A code being typed or pasted, as it is shown: "ABCD-EFGH-JK". */
export function formatShareCode(text: string): string {
  const code = text.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, LENGTH);
  return code.match(/.{1,4}/g)?.join("-") ?? "";
}

export function isShareCodeComplete(text: string): boolean {
  return text.replace(/-/g, "").length === LENGTH;
}

/**
 * Whether an iPhone or iPad made the code. After the fixed `Z`, the second
 * character starts with the sender's platform (`code.rs` in `tape-rendezvous`).
 */
export function isShareCodeFromApple(code: string): boolean {
  return /^Z[89A-F]/.test(code.toUpperCase());
}

/** The code a QR holds, or `null` when it is not one of Tape's. The core checks the code itself. */
export function shareCodeFromQr(data: string): string | null {
  const code = data.trim().toUpperCase().replace(/-/g, "");
  return /^[A-Z0-9]{12}$/.test(code) ? code : null;
}
