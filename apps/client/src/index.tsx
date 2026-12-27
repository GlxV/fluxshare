import React, { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/tauri";
import { listen } from "@tauri-apps/api/event";
import { appWindow } from "@tauri-apps/api/window";
import { open as pick } from "@tauri-apps/api/dialog";
import { open } from "@tauri-apps/api/shell";
import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from "@tauri-apps/api/notification";
import QRCode from "react-qr-code";
import {
  ArrowUpRight,
  Upload,
  FolderOpen,
  FilePlus2,
  Globe2,
  Monitor,
  SlidersHorizontal,
  File,
  Check,
  Copy,
  X,
  History,
  Settings2,
  LoaderCircle,
  Square,
  LockKeyhole,
  Trash2,
  ArrowDownToLine,
  Eye,
  Radio,
  ArrowUp,
  ChevronDown,
  Plus,
} from "lucide-react";
import {
  Item,
  RecordRow,
  Status,
  bytes as formatBytes,
  defaults,
  phases,
  upsert,
  label,
  load,
  write,
} from "./lib/share";
import { type Language, translate } from "./lib/i18n";
import { useUpdates } from "./lib/update";
import "./style.css";

const icons = [Upload, History, Settings2];
const tabs = ["Compartilhar", "Histórico", "Ajustes"];

const desktop = "__TAURI_IPC__" in window;
const stamp = (time: number, locale: Language) =>
  new Date(time).toLocaleString(locale, {
    dateStyle: "short",
    timeStyle: "short",
  });

const ask = async () =>
  (await isPermissionGranted()) || (await requestPermission()) === "granted";
function Mascot({ mode }: { mode: "sleep" | "think" | "ready" }) {
  const [step, setStep] = useState<"think" | "blink" | "awake">("think");
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  useEffect(() => {
    if (mode !== "ready" || reduced) {
      setStep("think");
      return;
    }
    const blink = window.setTimeout(() => setStep("blink"), 2350);
    const awake = window.setTimeout(() => setStep("awake"), 2500);
    return () => {
      window.clearTimeout(blink);
      window.clearTimeout(awake);
    };
  }, [mode, reduced]);
  const pose = mode === "ready" ? (reduced ? "awake" : step) : mode;
  return (
    <img
      className="mascot"
      data-pose={pose}
      src={"/brand/mascot.svg#" + pose}
      alt=""
    />
  );
}
function App() {
  const [lang, setLang] = useState<Language>(() =>
    load<string>("flux3-language", "pt-BR") === "en" ? "en" : "pt-BR",
  );
  useEffect(() => {
    document.documentElement.lang = lang;
    write("flux3-language", lang);
  }, [lang]);
  const t = (s: string) => translate(lang, s);
  const clock = (time: number) => new Date(time).toLocaleTimeString(lang);
  const bytes = (value: number) => formatBytes(value, lang);
  const updates = useUpdates(desktop);

  const [tab, setTab] = useState(0),
    [items, setItems] = useState<Item[]>([]),
    [status, setStatus] = useState<Status | null>(null);
  const [opts, setOpts] = useState(() => ({
    ...defaults,
    ...load("flux3-options", defaults),
  }));
  const [history, setHistory] = useState<RecordRow[]>(() =>
    load("flux3-history", []),
  );
  const [password, setPassword] = useState(""),
    [limits, setLimits] = useState(false),
    [busy, setBusy] = useState(""),
    [drag, setDrag] = useState(false);
  const [error, setError] = useState(""),
    [toast, setToast] = useState(""),
    [speed, setSpeed] = useState<Record<string, number>>({});
  const [explorer, setExplorer] = useState<{
    supported: boolean;
    enabled: boolean;
  }>();
  const [pending, setPending] = useState<string[]>([]);
  const current = useRef(status),
    selection = useRef(items),
    prefs = useRef(opts),
    work = useRef(0),
    loading = useRef(false);
  const tracked = useRef(new Set<string>()),
    start = useRef(0);
  current.current = status;
  selection.current = items;
  prefs.current = opts;
  const live = !!status && !["stopped", "failed"].includes(status.phase);
  const name =
    items.length === 1 ? items[0].name : items.length + " " + t("arquivos");
  const total = items.reduce((n, x) => n + x.size, 0);
  const configure = (change: Partial<typeof opts>) =>
    setOpts((prev) => ({ ...prev, ...change }));
  useEffect(() => write("flux3-options", opts), [opts]);
  useEffect(() => write("flux3-history", history), [history]);
  useEffect(() => {
    if (toast) {
      const t = setTimeout(() => setToast(""), 3200);
      return () => clearTimeout(t);
    }
  }, [toast]);
  function fail(e: unknown) {
    setError(String(e));
  }
  function publish(s: Status) {
    current.current = s;
    setStatus(s);
    const o = prefs.current;
    if (o.remember && start.current && (s.url || s.completed || s.views)) {
      const files = selection.current;
      const row = {
        id: s.id,
        views: s.views,
        completed: s.completed,
        traffic: s.traffic,
        lan: o.lan,
        time: start.current,
        name: files.length === 1 ? files[0].name : files.length + " arquivos",
        itemCount: files.length,
      };
      setHistory((h) =>
        h[0]?.id === row.id &&
        h[0].views === row.views &&
        h[0].completed === row.completed &&
        h[0].traffic === row.traffic
          ? h
          : upsert(h, row),
      );
    }
    for (const d of s.downloads) {
      for (const event of [
        "Download iniciado",
        ...(d.done ? ["Envio concluído"] : []),
        ...(d.confirmed ? ["Gravação confirmada pelo navegador"] : []),
      ]) {
        const k = d.id + event;
        if (tracked.current.has(k)) continue;
        tracked.current.add(k);
        if (o.notify)
          try {
            sendNotification({
              title:
                "FluxShare · " +
                translate(load<Language>("flux3-language", "pt-BR"), event),
              body: d.name,
            });
          } catch {
            setToast(event);
          }
      }
    }
  }
  useEffect(() => {
    if (!desktop) return;
    const resume = async () => {
      const requests = await invoke<{ paths: string[] }[]>(
        "consume_pending_explorer_share_requests",
      );
      const paths = requests.flatMap((x) => x.paths);
      if (paths.length) {
        setTab(0);
        if (current.current || loading.current)
          setPending((old) => [...old, ...paths]);
        else void select(paths);
      }
    };
    const handles = [
      appWindow.onFileDropEvent((e) => {
        setDrag(e.payload.type === "hover");
        if (e.payload.type === "drop") {
          const paths = e.payload.paths;
          setTab(0);
          if (current.current || loading.current)
            setPending((old) => [...old, ...paths]);
          else void select(paths);
        }
      }),
      listen("fluxshare://explorer-share-request", resume),
      listen<{ jobId: string; progress: number | null }>(
        "fluxshare://import-progress",
        ({ payload: p }) => {
          if (loading.current && p.jobId === String(work.current))
            setBusy(
              "Compactando pasta · " +
                Math.round(100 * (p.progress ?? 0)) +
                "%",
            );
        },
      ),
    ];
    void Promise.all(handles).then(resume).catch(fail);
    invoke<{ supported: boolean; enabled: boolean }>(
      "get_explorer_integration_status",
    )
      .then(setExplorer)
      .catch(fail);
    return () => {
      handles.forEach((p) => void p.then((f) => f()));
    };
  }, []);
  useEffect(() => {
    if (!live) return;
    let stopped = false,
      timer = 0,
      prev = current.current!,
      time = performance.now();
    const poll = async () => {
      try {
        const s = await invoke<Status>("tunnel_status");
        if (stopped || s.id !== current.current?.id) return;
        const now = performance.now(),
          dt = Math.max(1, now - time) / 1000;
        const rates: Record<string, number> = {
          total: (s.traffic - prev.traffic) / dt,
        };
        for (const d of s.downloads)
          rates[d.id] =
            (d.traffic -
              (prev.downloads.find((x) => x.id === d.id)?.traffic ?? 0)) /
            dt;
        setSpeed(rates);
        prev = s;
        time = now;
        publish(s);
      } catch (e) {
        if (!stopped) fail(e);
      }
      if (!stopped) timer = window.setTimeout(poll, 600);
    };
    timer = window.setTimeout(poll, 300);
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [live, status?.id]);
  async function select(paths: string[]) {
    if (!paths.length || loading.current || current.current) return;
    const id = ++work.current;
    loading.current = true;
    setBusy("Preparando seleção");
    setError("");
    try {
      const next: Item[] = [];
      for (const path of paths) {
        if (id !== work.current) return;
        const f = await invoke<Item>("inspect_path", { path });
        if (!next.some((x) => x.path === f.path)) next.push(f);
      }
      if (id === work.current) {
        setItems(next);
        setTab(0);
      }
    } catch (e) {
      if (id === work.current) fail(e);
    } finally {
      if (id === work.current) {
        setBusy("");
        loading.current = false;
      }
    }
  }
  async function browse(directory = false) {
    if (!desktop) {
      setError("Abra o aplicativo FluxShare para selecionar arquivos.");
      return;
    }
    try {
      const result = await pick({ multiple: !directory, directory });
      if (result) await select(Array.isArray(result) ? result : [result]);
    } catch (e) {
      fail(e);
    }
  }
  async function share() {
    if (loading.current || live || !items.length) return;
    const id = ++work.current;
    loading.current = true;
    setBusy("Preparando arquivos");
    setError("");
    setStatus(null);
    tracked.current.clear();
    setSpeed({});
    try {
      const files: string[] = [];
      for (const item of items) {
        if (item.isDir) {
          const archive = await invoke<{ archivePath: string }>(
            "prepare_folder_archive",
            { path: item.path, name: item.name, jobId: String(id) },
          );
          if (id !== work.current) return;
          files.push(archive.archivePath);
        } else files.push(item.path);
      }
      if (id !== work.current) return;
      setBusy("Iniciando servidor");
      start.current = Date.now();
      const s = await invoke<Status>("start_host", {
        files,
        options: { ...opts, password },
      });
      if (id !== work.current) {
        await invoke("stop_host");
        return;
      }
      publish(s);
    } catch (e) {
      await invoke("cancel_import", { jobId: String(id) }).catch(() => {});
      if (id === work.current) fail(e);
    } finally {
      if (id === work.current) {
        loading.current = false;
        setBusy("");
      }
    }
  }
  async function stop() {
    const id = work.current++;
    try {
      if (loading.current) await invoke("cancel_import", { jobId: String(id) });
      if (live) await invoke("stop_host");
      if (live) publish(await invoke<Status>("tunnel_status"));
    } catch (e) {
      fail(e);
    } finally {
      loading.current = false;
      setBusy("");
    }
  }
  function reset() {
    current.current = null;
    setStatus(null);
    setItems([]);
    setPassword("");
    setError("");
    setLimits(false);
    start.current = 0;
    if (pending.length) {
      setPending([]);
      void select(pending);
    }
  }
  async function copy() {
    try {
      await navigator.clipboard.writeText(status!.url!);
      setToast("Link copiado");
    } catch {
      setError("Selecione o link e pressione Ctrl+C.");
    }
  }
  const numeric = (
    key: "minutes" | "limit" | "kib",
    text: string,
    max: number,
  ) => (
    <label>
      {t(text)}
      <input
        type="number"
        min="0"
        max={max}
        value={opts[key] || ""}
        placeholder={t("Sem limite")}
        onChange={(e) =>
          configure({
            [key]: Math.max(
              0,
              Math.min(max, Math.trunc(Number(e.target.value))),
            ),
          })
        }
      />
    </label>
  );
  const controls = (
    <div className="fields">
      {numeric("minutes", "Expirar em (min)", 525600)}
      {numeric("limit", "Downloads completos", 100000)}
      {numeric("kib", "Upload (KiB/s)", 1000000)}
      <label>
        {t("Senha desta sessão")}
        <input
          autoComplete="new-password"
          type="password"
          maxLength={60}
          value={password}
          placeholder={t("Opcional")}
          onChange={(e) => setPassword(e.target.value)}
        />
      </label>
      <label className="line">
        <input
          type="checkbox"
          checked={opts.limit === 1}
          onChange={(e) => configure({ limit: e.target.checked ? 1 : 0 })}
        />{" "}
        {t("Encerrar após o primeiro download")}
      </label>
    </div>
  );
  const activity = status && (
    <section className="activity">
      <div className="stats">
        {[
          [Eye, "Acessos", status.views],
          [ArrowDownToLine, "Enviados", status.completed],
          [Radio, "Tráfego", bytes(status.traffic)],
          [ArrowUp, "Upload", bytes(live ? speed.total || 0 : 0) + "/s"],
        ].map(([Icon, label, value]: any) => (
          <div key={label}>
            <small>
              <Icon />
              {t(label)}
            </small>
            <b>{value}</b>
          </div>
        ))}
      </div>
      {!status.downloads.length && (
        <p className="quiet">
          {live
            ? t("Aguardando o primeiro download")
            : t("Nenhum download registrado")}
        </p>
      )}
      {[...status.downloads].reverse().map((d, i) => (
        <div className="row transfer" key={d.id}>
          <File />
          <div className="grow">
            <b>{d.name}</b>
            <small>
              Download {status.downloads.length - i} · {t(label(d))}{" "}
              {d.active && " · " + bytes(speed[d.id] || 0) + "/s"}
            </small>
            <progress
              value={d.done ? 1 : d.bytes / Math.max(d.size, 1)}
              max="1"
            />
          </div>
          <code>
            {bytes(d.bytes)} / {bytes(d.size)}
          </code>
        </div>
      ))}
    </section>
  );
  const logs = (
    <details>
      <summary>{t("Registro técnico")}</summary>
      <pre>
        {status?.logs
          .map(
            (l) =>
              clock(Number(l.split(" ")[0])) +
              "  " +
              t(l.slice(l.indexOf(" ") + 1)),
          )
          .join("\n") || t("Nenhum evento nesta sessão.")}
      </pre>
    </details>
  );
  const stage =
    status?.phase === "component" && status.componentProgress != null
      ? t("Baixando cloudflared") + " · " + status.componentProgress + "%"
      : t(busy || phases[status?.phase || ""] || "Pronto para compartilhar");
  return (
    <div className="app">
      <header>
        <nav>
          {tabs.map((title, i) => {
            const Icon = icons[i];

            return (
              <button
                key={title}
                aria-current={tab === i ? "page" : undefined}
                onClick={() => setTab(i)}
              >
                <Icon />
                {t(title)}
              </button>
            );
          })}
        </nav>
      </header>
      <main>
        <div className="wrap" key={tab}>
          {error && (
            <div role="alert">
              {t(error)}
              <button aria-label={t("Fechar")} onClick={() => setError("")}>
                <X />
              </button>
            </div>
          )}
          {pending.length > 0 && (
            <div className="row">
              <span className="grow">
                {pending.length} {t("item(ns) na fila")}
              </span>
              {!live && !busy && (
                <button onClick={reset}>{t("Preparar seleção")}</button>
              )}
              <button
                aria-label={t("Limpar fila")}
                onClick={() => setPending([])}
              >
                <X />
              </button>
            </div>
          )}
          {tab === 0 &&
            (!status && !busy ? (
              <section className="compose">
                <div className={"drop" + (drag ? " over" : "")}>
                  <Mascot
                    mode={drag ? "think" : items.length ? "ready" : "sleep"}
                  />
                  <h1>
                    {drag
                      ? t("Solte aqui")
                      : items.length
                        ? t("Pronto para enviar")
                        : t("Arraste arquivos aqui")}
                  </h1>
                  {!items.length ? (
                    <div className="actions">
                      <button className="primary" onClick={() => browse()}>
                        <FilePlus2 />
                        {t("Escolher arquivos")}
                      </button>
                      <button
                        className="secondary"
                        onClick={() => browse(true)}
                      >
                        <FolderOpen />
                        {t("Escolher pasta")}
                      </button>
                    </div>
                  ) : (
                    <>
                      <div className="list">
                        {items.map((f) => (
                          <div className="row" key={f.path}>
                            {f.isDir ? <FolderOpen /> : <File />}
                            <b className="grow">{f.name}</b>
                            <code>
                              {f.isDir ? t("Pasta · ZIP") : bytes(f.size)}
                            </code>
                            <button
                              aria-label={t("Remover") + " " + f.name}
                              onClick={() =>
                                setItems(items.filter((i) => i !== f))
                              }
                            >
                              <X />
                            </button>
                          </div>
                        ))}
                      </div>
                    </>
                  )}
                  {items.length > 0 && (
                    <div className="actions">
                      <button className="primary" onClick={share}>
                        <Upload />
                        {t("Criar link")}
                        {items.every((x) => !x.isDir) && " · " + bytes(total)}
                      </button>
                      <button className="secondary" onClick={reset}>
                        <X />
                        {t("Limpar")}
                      </button>
                    </div>
                  )}
                </div>
                <div className="options">
                  <div className="switch">
                    {["Internet", "Rede local"].map((l, i) => (
                      <button
                        key={l}
                        title={
                          i
                            ? t(
                                "HTTP sem criptografia. Use uma rede confiável.",
                              )
                            : t("Link público pelo Cloudflare")
                        }
                        aria-pressed={opts.lan === !!i}
                        onClick={() => configure({ lan: !!i })}
                      >
                        {i ? <Monitor /> : <Globe2 />}
                        {t(l)}
                      </button>
                    ))}
                  </div>
                  <button
                    aria-expanded={limits}
                    onClick={() => setLimits(!limits)}
                  >
                    <SlidersHorizontal />
                    {t("Acesso e limites")} {password && <LockKeyhole />}
                    {opts.limit || opts.minutes || opts.kib ? (
                      <strong className="configured">●</strong>
                    ) : null}
                    <ChevronDown />
                  </button>
                </div>
                {limits && controls}
              </section>
            ) : (
              <section>
                {busy ||
                (live && !status?.url && status?.phase !== "draining") ? (
                  <div className="loading">
                    <Mascot mode="think" />
                    <div className="actions">
                      <LoaderCircle className="spin" />
                      {stage}
                    </div>
                    {status?.phase === "component" &&
                      status.componentProgress != null && (
                        <progress
                          aria-label={stage}
                          value={status.componentProgress}
                          max="100"
                        />
                      )}
                  </div>
                ) : (
                  <>
                    <div className="title line session">
                      <img src="/brand/mascot.svg#awake" alt="" />
                      <h1>{stage}</h1>
                      {status?.expires && live ? (
                        <code>
                          {t("Até")} {clock(status.expires)}
                        </code>
                      ) : null}
                      {status?.url && (
                        <button className="danger" onClick={stop}>
                          <Square />
                          {t("Encerrar")}
                        </button>
                      )}
                    </div>
                    <div className="row">
                      <File />
                      <b className="grow">{name}</b>
                      <code>{opts.lan ? "LAN" : "Internet"}</code>
                      {password && <LockKeyhole />}
                    </div>
                    {status?.error && <div role="alert">{t(status.error)}</div>}
                    {status?.dnsNotice && status.url && (
                      <small>
                        {t(
                          "Verificado pelo DNS da Cloudflare. O DNS desta rede ainda não reconhece o endereço. Pode levar alguns minutos para abrir aqui.",
                        )}
                      </small>
                    )}
                    {status?.url && (
                      <div className="linkbox">
                        <div className="grow">
                          <small>
                            {opts.lan ? t("ENDEREÇO LOCAL") : t("LINK PÚBLICO")}
                          </small>
                          <input
                            aria-label="Link"
                            readOnly
                            onFocus={(e) => e.target.select()}
                            value={status.url}
                          />
                          <div className="actions">
                            <button className="primary" onClick={copy}>
                              <Copy />
                              {t("Copiar link")}
                            </button>
                            <button
                              className="secondary"
                              onClick={() => open(status.url!).catch(fail)}
                            >
                              {t("Abrir")}
                              <ArrowUpRight />
                            </button>
                          </div>
                        </div>
                        <div className="qr">
                          <QRCode value={status.url} size={120} />
                        </div>
                      </div>
                    )}
                    {status?.phase !== "failed" && activity}
                  </>
                )}
                <div className="line end">
                  {!busy && logs}
                  {status?.url ? null : live || busy ? (
                    <button className="danger" onClick={stop}>
                      <Square />
                      {status?.url ? t("Encerrar") : t("Cancelar")}
                    </button>
                  ) : (
                    <div className="actions">
                      <button onClick={reset}>
                        <Plus />
                        {t("Novo envio")}
                      </button>
                      <button className="primary" onClick={share}>
                        {status?.error
                          ? t("Tentar novamente")
                          : t("Compartilhar de novo")}
                      </button>
                    </div>
                  )}
                </div>
                {!live && !busy && (
                  <button
                    onClick={() => {
                      current.current = null;
                      setStatus(null);
                      setLimits(true);
                    }}
                  >
                    {t("Editar seleção e limites")}
                  </button>
                )}
              </section>
            ))}
          {tab === 1 && (
            <section>
              <div className="line title">
                <h1>{t("Histórico")}</h1>
                {!!history.length && (
                  <button
                    onClick={() => {
                      start.current = 0;
                      setHistory([]);
                    }}
                  >
                    <Trash2 />
                    {t("Limpar histórico")}
                  </button>
                )}
              </div>

              {!history.length && (
                <div className="empty">
                  <History />
                  <h2>{t("Nenhum compartilhamento ainda")}</h2>
                  <button className="secondary" onClick={() => setTab(0)}>
                    {t("Compartilhar arquivos")}
                  </button>
                </div>
              )}
              {history.map((r) => (
                <div key={r.id} className="row">
                  {r.lan ? <Monitor /> : <Globe2 />}
                  <div className="grow">
                    <b>
                      {r.itemCount && r.itemCount > 1
                        ? r.itemCount + " " + t("arquivos")
                        : r.name}
                    </b>
                    <small>
                      {stamp(r.time, lang)} ·{" "}
                      {r.lan ? t("Rede local") : "Internet"}
                    </small>
                  </div>
                  <small>
                    {r.views} {r.views === 1 ? t("acesso") : t("acessos")} ·{" "}
                    {r.completed} {r.completed === 1 ? t("envio") : t("envios")}
                  </small>
                  <code>{bytes(r.traffic)}</code>
                </div>
              ))}
            </section>
          )}
          {tab === 2 && (
            <section>
              <h1>{t("Ajustes")}</h1>
              <h2>{t("Preferências")}</h2>
              <label className="row">
                <span className="grow">{t("Idioma")}</span>
                <select
                  value={lang}
                  onChange={(e) =>
                    setLang(e.target.value === "en" ? "en" : "pt-BR")
                  }
                >
                  <option value="pt-BR">Português (Brasil)</option>
                  <option value="en">English</option>
                </select>
              </label>
              <label className="row">
                <span className="grow">
                  {t("Atualizar automaticamente ao fechar")}
                </span>
                <input
                  type="checkbox"
                  checked={updates.auto}
                  onChange={(e) => updates.toggle(e.target.checked)}
                />
              </label>
              <label className="row">
                <span className="grow">{t("Notificações de download")}</span>
                <input
                  type="checkbox"
                  checked={opts.notify}
                  onChange={async (e) => {
                    try {
                      const on = e.target.checked;
                      if (on && !(await ask()))
                        throw Error(
                          "Permita as notificações do FluxShare no Windows.",
                        );
                      configure({ notify: on });
                    } catch (e) {
                      fail(e);
                    }
                  }}
                />
              </label>
              <label className="row">
                <span className="grow">{t("Salvar histórico local")}</span>
                <input
                  type="checkbox"
                  checked={opts.remember}
                  onChange={(e) => configure({ remember: e.target.checked })}
                />
              </label>
              {explorer?.supported && (
                <label className="row">
                  <span className="grow">{t("Menu do Explorer")}</span>
                  <input
                    type="checkbox"
                    checked={explorer.enabled}
                    onChange={(e) =>
                      invoke<typeof explorer>(
                        "set_explorer_context_menu_enabled",
                        { enabled: e.target.checked },
                      )
                        .then(setExplorer)
                        .catch(fail)
                    }
                  />
                </label>
              )}
              <h2>{t("Compartilhamento")}</h2>
              {live || busy ? (
                <p>{t("Encerre a sessão para alterar os limites.")}</p>
              ) : (
                controls
              )}
              <h2>FluxShare 3.0.0</h2>
              {logs}
              <div className="actions">
                <button
                  className="secondary"
                  onClick={() => void updates.check()}
                  disabled={updates.checking || !!updates.version}
                >
                  {t(
                    updates.auto
                      ? "Verificar atualizações"
                      : "Buscar e instalar ao fechar",
                  )}
                </button>
                <button
                  onClick={() =>
                    open("https://github.com/GlxV/fluxshare/releases").catch(
                      fail,
                    )
                  }
                >
                  {t("Versões")}
                  <ArrowUpRight />
                </button>
              </div>
              <p role="status">
                {t(updates.message)} {updates.version}
              </p>
            </section>
          )}
        </div>
      </main>
      <footer>
        <span aria-live="polite">
          <i className={status?.url ? "green" : ""} />
          {live || busy
            ? stage
            : opts.lan
              ? t("Rede local · HTTP")
              : "Internet"}
        </span>
        <span>
          {updates.version &&
            t("Instalar ao fechar") + " · " + updates.version + " / "}
          v3.0.0
        </span>
      </footer>
      {toast && (
        <div className="toast" role="status">
          <Check />
          {t(toast)}
        </div>
      )}
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
