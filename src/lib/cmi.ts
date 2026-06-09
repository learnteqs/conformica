// Mirrors the Rust `cmi::CmiElement` returned by get_cmi_model.

export interface CmiWrite {
  seq: number;
  value: string;
}

export interface CmiElement {
  element: string;
  value: string;
  /** Content-side permission: "wo" (write-only) or "rw" (read/write). */
  permission: string;
  writes: CmiWrite[];
}

/** Mirrors the Rust `cmi::ResumeState` returned by get_resume_state (SES-05). */
export interface ResumeState {
  entry: string;
  suspend_data: string;
}

/** Mirrors the Rust `cmi::TotalTime` returned by get_total_time (SES-05). */
export interface TotalTime {
  element: string;
  value: string;
  sessions: number;
}
