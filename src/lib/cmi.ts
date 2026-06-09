// Mirrors the Rust `cmi::CmiElement` returned by get_cmi_model.

export interface CmiWrite {
  seq: number;
  value: string;
}

export interface CmiElement {
  element: string;
  value: string;
  writes: CmiWrite[];
}

/** Mirrors the Rust `cmi::ResumeState` returned by get_resume_state (SES-05). */
export interface ResumeState {
  entry: string;
  suspend_data: string;
}
