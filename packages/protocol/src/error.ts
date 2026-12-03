import type { ErrorCode, PlatformError } from './generated/index';

/** What every Qordia call rejects with: the one public error model, as an `Error`. */
export class QordiaError extends Error implements PlatformError {
  override readonly name = 'QordiaError';
  /** The stable category to act on. */
  readonly code: ErrorCode;
  /** Structured context, such as the JSON path of an invalid field. */
  readonly details: Record<string, unknown>;

  constructor({ code, message, details = {} }: PlatformError) {
    super(message);
    this.code = code;
    this.details = details;
  }

  /** `error` as a `QordiaError`: a `PlatformError` as it is, and anything else as `internal`. */
  static from(error: unknown): QordiaError {
    if (error instanceof QordiaError) {
      return error;
    }
    // A `PlatformError` from the runtime, or a `QordiaError` from the preload, which has its own
    // copy of this class. Other errors have codes of their own, such as `DOMException`.
    const known =
      typeof error === 'object' &&
      error !== null &&
      'code' in error &&
      (!(error instanceof Error) || error.name === 'QordiaError');
    return new QordiaError(
      known ? (error as PlatformError) : { code: 'internal', message: String(error) },
    );
  }
}
