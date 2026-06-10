// Mirrors the Rust `about_info` command — tool identity + license inventory for
// the About dialog (NFR-08).

export interface Component {
  name: string;
  license: string;
  role: string;
}

export interface AboutInfo {
  name: string;
  version: string;
  ruleset_version: string;
  description: string;
  license: string;
  repository: string;
  components: Component[];
}
