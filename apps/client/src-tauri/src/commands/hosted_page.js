(function () {
  async function copyText(text) {
    if (!text) return false;
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }

    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.setAttribute("readonly", "");
    textarea.style.position = "absolute";
    textarea.style.left = "-9999px";
    document.body.appendChild(textarea);
    textarea.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(textarea);
    return ok;
  }

  function flashLabel(node, nextLabel) {
    const original = node.dataset.label || node.textContent;
    node.dataset.label = original;
    node.textContent = nextLabel;
    clearTimeout(node._copyResetTimer);
    node._copyResetTimer = setTimeout(function () {
      node.textContent = original;
    }, 1400);
  }

  document
    .querySelectorAll("[data-copy], [data-copy-current], [data-copy-path]")
    .forEach(function (node) {
      node.addEventListener("click", async function () {
        const text =
          node.dataset.copyCurrent === "url"
            ? window.location.href
            : node.dataset.copyPath
              ? new URL(node.dataset.copyPath, window.location.href).href
              : node.dataset.copy || "";

        try {
          const copied = await copyText(text);
          flashLabel(
            node,
            copied ? pageLabel("Copiado") : pageLabel("Falha ao copiar"),
          );
        } catch (_error) {
          flashLabel(node, pageLabel("Falha ao copiar"));
        }
      });
    });
})();

// Keep the native link for browser-managed downloads and range retries.
// A new click gets a new ticket while the browser retries the same URL.
for (const anchor of document.querySelectorAll("a[download]")) {
  const path = new URL(anchor.href).pathname;
  const ticket = () =>
    Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) =>
      b.toString(16).padStart(2, "0"),
    ).join("");
  anchor.href = path + "?ticket=" + ticket();
  anchor.addEventListener("click", () => {
    anchor.href = path + "?ticket=" + ticket();
  });
  if (!window.showSaveFilePicker) continue;
  const save = document.createElement("button");
  save.textContent = pageLabel("Salvar como…");
  save.className = "utility-button";
  const actions = anchor.closest(".actions");
  if (actions) actions.querySelector(".utility-row").append(save);
  else anchor.after(save);
  save.onclick = async () => {
    save.disabled = true;
    const key = ticket();
    const [base, id] = path.split("/download/");
    try {
      const file = await showSaveFilePicker({ suggestedName: anchor.download });
      const response = await fetch(path + "?ticket=" + key);
      if (!response.ok || !response.body) throw Error("Download indisponível");
      save.textContent = pageLabel("Salvando…");
      await response.body.pipeTo(await file.createWritable());
      save.textContent = pageLabel("Salvo");
      await fetch(base + "/receipt/" + id + "-" + key, {
        method: "POST",
        keepalive: true,
      }).catch(() => {});
    } catch (e) {
      save.textContent =
        e.name === "AbortError"
          ? pageLabel("Salvar como…")
          : pageLabel("Falha · tentar novamente");
    } finally {
      save.disabled = false;
    }
  };
}
