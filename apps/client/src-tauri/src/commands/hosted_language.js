// Only localize interface labels. Never translate filenames, user content or URLs.
const pageLabel = (() => {
  const entries = [
    ["Baixar arquivo", "Download file"],
    ["Abrir leitura", "Open document"],
    ["Abrir prévia", "Open preview"],
    ["Abrir PDF", "Open PDF"],
    ["Prévia de texto", "Text preview"],
    ["Copiar nome", "Copy name"],
    ["Copiar link", "Copy link"],
    ["Copiar link direto", "Copy direct link"],
    ["Baixar", "Download"],
    ["Outros arquivos", "Other files"],
    ["Detalhes técnicos", "Technical details"],
    ["Detalhes do arquivo", "File details"],
    ["Formato", "Format"],
    ["Tipo", "Type"],
    ["Tamanho", "Size"],
    ["Prévia", "Preview"],
    ["Imagem", "Image"],
    ["Vídeo", "Video"],
    ["Áudio", "Audio"],
    ["Código", "Code"],
    ["Arquivo", "File"],
    ["Compactado", "Archive"],
    ["Documento", "Document"],
    ["Prévia indisponível", "Preview unavailable"],
    ["Prévia integrada", "Inline preview"],
    ["Somente download", "Download only"],
    [
      "Prévia desativada pelo limite de downloads",
      "Preview disabled due to the download limit",
    ],
    ["Arquivo protegido", "Protected file"],
    ["Acesso protegido", "Protected share"],
    ["Acessar arquivos", "Access files"],
    ["Protegido", "Protected"],
    ["Senha", "Password"],
    ["Senha incorreta. Tente novamente.", "Incorrect password. Try again."],
    [
      "Peça a senha a quem compartilhou este link.",
      "Ask the sender for the password.",
    ],
    ["Copiado", "Copied"],
    ["Falha ao copiar", "Copy failed"],
    ["Salvar como…", "Save as…"],
    ["Salvando…", "Saving…"],
    ["Salvo", "Saved"],
    ["Falha · tentar novamente", "Failed · try again"],
    ["Compartilhamento indisponível", "Share unavailable"],
    [
      "Este link público não corresponde mais ao compartilhamento ativo.",
      "This link is no longer active.",
    ],
    ["Arquivo indisponível", "File unavailable"],
    [
      "Este arquivo não está mais disponível para download. O compartilhamento pode ter expirado ou ter sido encerrado.",
      "This file is no longer available. The share may have expired or ended.",
    ],
    ["Faixa inválida", "Invalid range"],
    ["Intervalo inválido", "Invalid range"],
    [
      "O navegador pediu um trecho do arquivo que não existe mais neste compartilhamento.",
      "The requested file range is no longer available.",
    ],
    ["Limite atingido", "Limit reached"],
    ["Tente novamente mais tarde.", "Try again later."],
    ["Falha ao preparar o download", "Could not prepare the download"],
    [
      "O arquivo existe, mas não pôde ser transmitido agora. Atualize a página e tente novamente.",
      "The file could not be sent. Refresh the page and try again.",
    ],
    ["Baixar original", "Download original"],
    ["Indisponível", "Unavailable"],
    ["Aviso", "Notice"],
    ["Prévia expirada", "Preview expired"],
    ["Prévia não suportada", "Preview not supported"],
    [
      "O arquivo foi alterado. Peça um novo link ao remetente.",
      "This file changed after the share was created. Ask the sender for a fresh link.",
    ],
    [
      "A prévia expirou ou o remetente encerrou o envio.",
      "This preview is no longer available. The file may have expired or the sender may have stopped sharing it.",
    ],
    [
      "Baixe o arquivo para abrir este formato.",
      "This file type does not expose a safe inline renderer yet. Download the original file to open it locally.",
    ],
    ["Prévia de PDF", "PDF preview"],
    ["Prévia de DOCX", "DOCX preview"],
    ["Prévia de JSON", "JSON preview"],
    ["Prévia de CSV", "CSV preview"],
    ["Prévia de Markdown", "Markdown preview"],
  ];
  const en = /^en\b/i.test(navigator.language);
  document.documentElement.lang = en ? "en" : "pt-BR";
  const words = new Map(
    entries.map(([pt, english]) => (en ? [pt, english] : [english, pt])),
  );
  function translate(text) {
    if (words.has(text)) return words.get(text);
    if (!en) return text;
    return text
      .replace(
        /^(\d+) arquivos?$/,
        (_, n) => n + (n === "1" ? " file" : " files"),
      )
      .replace(/^(\d+) adicionais$/, "$1 more")
      .replace(
        /^Exibindo os primeiros (.*?) nesta .*$/,
        "Showing the first $1. Download the file for the full content.",
      );
  }
  const labels =
    ".topbar__status span, .viewer__placeholder-title, .button, .utility-button, .meta-row__item:first-child, .details summary, .detail-label, .detail-grid > div:nth-child(2) .detail-value, .detail-grid > div:last-child .detail-value, .file-list__item-link, .file-list__title, .file-list__copy, .status-card h1, .status-card p, .status-card__copy, .preview-frame__header, .preview-frame__state-title, .preview-frame__state-copy, .preview-frame__notice, .preview-frame__action";
  for (const node of document.querySelectorAll(labels)) {
    for (const part of node.childNodes) {
      if (part.nodeType === Node.TEXT_NODE)
        part.textContent = translate(part.textContent.trim());
    }
  }
  for (const attr of ["placeholder", "aria-label"]) {
    for (const el of document.querySelectorAll("[" + attr + "]")) {
      el.setAttribute(attr, translate(el.getAttribute(attr)));
    }
  }
  if (document.querySelector(".status-card h1"))
    document.title =
      document.querySelector(".status-card h1").textContent + " · FluxShare";
  return translate;
})();
