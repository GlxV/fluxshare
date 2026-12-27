export type Item = { path: string; name: string; isDir: boolean; size: number };
export type Download = {
  id: string;
  name: string;
  bytes: number;
  size: number;
  traffic: number;
  done: boolean;
  confirmed: boolean;
  active: boolean;
};
export type Status = {
  id: string;
  dnsNotice: boolean;
  componentProgress?: number | null;
  phase: string;
  url: string | null;
  views: number;
  completed: number;
  traffic: number;
  expires: number;
  error: string | null;
  logs: string[];
  downloads: Download[];
};
export type RecordRow = Pick<
  Status,
  "id" | "views" | "completed" | "traffic"
> & { name: string; time: number; itemCount?: number; lan: boolean };
export const defaults = {
  minutes: 0,
  limit: 0,
  kib: 0,
  lan: false,
  notify: false,
  remember: true,
};
export const phases: Record<string, string> = {
  component: "Verificando cloudflared",
  starting: "Preparando servidor",
  connecting: "Conectando ao Cloudflare",
  dns: "Aguardando propagação do DNS",
  checking: "Verificando o link",
  online: "Compartilhamento online",
  draining: "Finalizando download",
  failed: "Falha ao compartilhar",
  stopped: "Compartilhamento encerrado",
};
export function bytes(value: number, locale = "pt-BR") {
  const i = Math.min(4, Math.floor(Math.log2(Math.max(1, value)) / 10));
  return (
    (value / 1024 ** i).toLocaleString(locale, { maximumFractionDigits: 1 }) +
    " " +
    ["B", "KiB", "MiB", "GiB", "TiB"][i]
  );
}
export function label(item: Download) {
  if (item.confirmed) return "Gravação confirmada pelo navegador";
  if (item.done) return "Envio concluído";
  return item.active ? "Baixando" : "Interrompido";
}
export function upsert(history: RecordRow[], row: RecordRow) {
  return [row, ...history.filter((r) => r.id !== row.id)].slice(0, 100);
}
export function load<T>(key: string, fallback: T): T {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") ?? fallback;
  } catch {
    return fallback;
  }
}
export function write(key: string, data: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(data));
  } catch {
    console.warn("Armazenamento indisponível");
  }
}
