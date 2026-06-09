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
