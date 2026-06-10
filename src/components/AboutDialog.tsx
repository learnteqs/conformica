import { useEffect } from "react";
import type { AboutInfo } from "../lib/about";

// About dialog (NFR-08): tool identity, version, rule-set version, and the license
// inventory. A simple offline modal — closes on backdrop click, the close button,
// or Escape. The repository is shown as text (the app makes no outbound requests).

interface Props {
  info: AboutInfo | null;
  onClose: () => void;
}

function AboutDialog({ info, onClose }: Props) {
  useEffect(() => {
    if (!info) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [info, onClose]);

  if (!info) return null;

  return (
    <div className="modal" role="presentation" onClick={onClose}>
      <div
        className="modal__panel"
        role="dialog"
        aria-modal="true"
        aria-label={`About ${info.name}`}
        onClick={(e) => e.stopPropagation()}
      >
        {/* autoFocus moves focus into the modal on open (NFR-08 dialog). */}
        <button className="modal__close" onClick={onClose} aria-label="Close" autoFocus>
          ×
        </button>
        <h2 className="about__title">
          {info.name} <span className="about__version">v{info.version}</span>
        </h2>
        <p className="about__desc">{info.description}</p>
        <dl className="about__meta">
          <dt>License</dt>
          <dd>{info.license} — open-source by Learnteq Solutions</dd>
          <dt>Rule set</dt>
          <dd>v{info.ruleset_version}</dd>
          <dt>Repository</dt>
          <dd className="about__repo">{info.repository}</dd>
        </dl>
        <h3 className="about__subtitle">Components &amp; licenses</h3>
        <ul className="about__components">
          {info.components.map((c) => (
            <li key={c.name}>
              <span className="about__cname">{c.name}</span>
              <span className="about__clicense">{c.license}</span>
              <span className="about__crole">{c.role}</span>
            </li>
          ))}
        </ul>
        <p className="about__note">
          The components above are MIT / Apache-2.0 / BSD; the full dependency tree also
          includes other permissive and weak-copyleft (e.g. MPL-2.0) licences via the
          Tauri toolchain — all compatible with this MIT release.
        </p>
      </div>
    </div>
  );
}

export default AboutDialog;
