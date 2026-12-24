def p(f,a,b,n=1):
    s=open(f,encoding='utf-8').read(); assert s.count(a)==n,(f,a,s.count(a)); open(f,'w',encoding='utf-8',newline='\n').write(s.replace(a,b))
L='src-tauri/src/lib.rs'
p(L,'mod cmi;\n','''mod cmi;
#[tauri::command]
fn probe_line(line: String) {
    use std::io::Write;
    if let Some(path) = std::env::var_os("CONFORMICA_PROBE_LOG") {
        let mut f = std::fs::File::options().create(true).append(true).open(&path).unwrap();
        writeln!(f, "{line}").unwrap();
    }
}
''')
p(L,'                take_opened_file\n            ],','                take_opened_file,\n                probe_line\n            ],')
p('src/App.tsx','  const allFindings = [\n','''  const probeName = pkg?.name;
  useEffect(() => {
    if (!probeName?.startsWith("case-")) return;
    const steps = probeName.replace(".zip", "").split("-").slice(3);
    const look = async (after: string) => {
      const v = await invoke<Verdict>("get_verdict");
      const h = await invoke<SessionHistoryEntry[]>("get_session_history");
      const r = async (sessions?: string) => {
        const j = await invoke<string>("export_report_json", { request: { include_event_logs: true, ...(sessions ? { sessions } : {}) } });
        const d = JSON.parse(j);
        return `${d.verdict.tier} [${d.findings.runtime.map((f: Finding) => f.rule_id + (f.message.includes("may be missing") ? "+LATE" : ""))}]`;
      };
      const ev = await invoke<SessionEvent[]>("get_session_events");
      const log = ev.map((e) => (e.kind === "session-start" ? `S${e.session_id}` : e.function.replace("LMS", ""))).join(" ");
      await invoke("probe_line", { line: `AFTER ${after}: live=${v.tier} sessions=${h.map((x) => x.tier + "/" + terminationLabel(x))} report=${await r()} all=${await r("all")} log: ${log}${error ? " MSG " + error : ""}` });
    };
    const press = (step: string) => {
      const all = [...document.querySelectorAll("button")];
      const b = step === "lesson2" ? all.filter((x) => x.title === "Launch")[1] : all.find((x) => x.textContent === step.replace("@", "-"));
      if (step !== "wait") b?.click();
      setTimeout(() => void look(step), probeName.includes("slow") ? 7500 : 900);
    };
    const gap = probeName.includes("slow") ? 8000 : 1200;
    steps.forEach((s, i) => setTimeout(() => press(s), 2500 + i * gap));
    setTimeout(() => void invoke("probe_line", { line: "END" }), 2700 + steps.length * gap);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [probeName]);

  const allFindings = [
''')
