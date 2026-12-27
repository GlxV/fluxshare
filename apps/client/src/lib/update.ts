import { invoke } from "@tauri-apps/api/tauri";
import { useState, useEffect, useRef, useCallback } from "react";
import { load, write } from "./share";

export function useUpdates(desktop: boolean) {
  const [auto, setAuto] = useState(() => load("flux3-auto-update", true));
  const [message, setMessage] = useState("");
  const [version, setVersion] = useState("");
  const [checking, setChecking] = useState(false);
  const request = useRef(0);
  const check = useCallback(async () => {
    const id = ++request.current;
    setChecking(true);
    setMessage("Verificando…");
    try {
      const value = await invoke<string | null>("check_update");
      if (id !== request.current) return;
      const next = typeof value === "string" ? value : "";
      setVersion(next);
      setMessage(
        next ? "Instalar ao fechar" : "Você está na versão mais recente",
      );
    } catch {
      if (id === request.current) setMessage("Falha na consulta");
    } finally {
      if (id === request.current) setChecking(false);
    }
  }, []);
  useEffect(() => {
    if (!desktop || !auto) return;
    void check();
    const timer = window.setInterval(check, 12 * 60 * 60 * 1000);
    return () => window.clearInterval(timer);
  }, [desktop, auto, check]);
  function toggle(enabled: boolean) {
    write("flux3-auto-update", enabled);
    setAuto(enabled);
    if (!enabled) {
      request.current++;
      setChecking(false);
      setMessage("");
      setVersion("");
      if (desktop)
        void invoke("cancel_update").catch(() =>
          setMessage("Falha na consulta"),
        );
    }
  }
  return { auto, checking, message, version, check, toggle };
}
