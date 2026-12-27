# FluxShare 3.0

Aplicativo Windows da GLXV para compartilhar arquivos e pastas por link. O destinatário usa o navegador. A versão 3 remove as salas P2P, WebRTC, QUIC do app e o servidor de sinalização.

[Baixar para Windows](https://github.com/GlxV/fluxshare/releases/latest) · [Histórico de versões](CHANGELOG.md)

## Uso

1. Escolha arquivos, selecione uma pasta ou arraste itens para a janela. Cada pasta vira um ZIP temporário. Reserve espaço local para os arquivos preparados.
2. Escolha Internet ou Rede local. No primeiro uso pela Internet, o FluxShare prepara o cloudflared automaticamente. Rede local usa HTTP no IPv4 privado da rota padrão, sem criptografia. Use apenas redes confiáveis e verifique o firewall. Uma VPN pode mudar a rota.
3. Em Acesso e limites, escolha senha opcional, prazo em minutos, número de downloads ou velocidade total de upload em KiB/s. Vazio ou zero desativa o limite. As preferências ficam no dispositivo. A senha vale para a seleção atual e não vai para o histórico.
4. Clique em Criar link. O link e o QR aparecem após verificação. Mantenha o app aberto até o fim. Compartilhe a senha por outro canal.
5. Encerre pelo painel. O app interrompe o servidor e o processo cloudflared da sessão. Depois de uma reconexão o link pode mudar.

## Idiomas e atualizações

Em Ajustes, selecione Português (Brasil) ou English. A preferência é local. A página de download acompanha o idioma do navegador do destinatário, em inglês para `en` ou em português por padrão.

No modo Internet, o FluxShare baixa e verifica o cloudflared quando necessário. O modo Rede local funciona sem esse componente.

O app procura [novas versões](https://github.com/GlxV/fluxshare/releases) ao abrir e a cada 12 horas. Ele verifica a assinatura da atualização e instala a nova versão ao fechar. Você pode desativar as atualizações automáticas em Ajustes.

## O que os indicadores medem

- Acessos contam carregamentos da página, inclusive recargas. Não identificam pessoas.
- Tráfego inclui bytes dos downloads e prévias transmitidas em fluxo, inclusive repetições. Não mede cabeçalhos ou todo o tráfego do computador.
- Envio concluído significa que o servidor entregou os bytes à camada HTTP. O navegador pode ainda estar salvando. Salvar como, quando disponível, envia uma confirmação após fechar a gravação. É um aviso do navegador, sem garantia independente de conservação do arquivo.
- Downloads nativos aceitam HTTP Range. A retomada depende do cliente, do mesmo endereço com ticket e da sessão ativa. Repetir um clique inicia outro download. O servidor soma trechos sem duplicar sobreposições de um mesmo ticket. O painel retém até 200 transferências recentes.
- Cada arquivo conta separadamente. Para entregar um conjunto com limite de um download, use uma pasta. Com limite ativo, a prévia é desativada. O servidor reserva vagas durante o envio e bloqueia novos downloads ao esgotar o limite. Aguarda seis segundos para confirmações antes de finalizar.
- O tempo começa na primeira verificação bem-sucedida. O modo Internet consulta a origem local e a pública. Em caso de falha de resolução do domínio recém-criado, pode consultar o DNS HTTPS da Cloudflare para esse hostname, sem incluir o caminho privado. Não modifica o DNS do sistema.
- O histórico local guarda até 100 sessões com nomes, horários e totais. As notificações são opcionais. O menu do Explorer prepara a seleção e aguarda o comando para criar o link.

## Desenvolvimento

Windows 10 ou 11 x64, WebView2, ferramentas C++ MSVC, Rust estável, Node 22.12+ e pnpm 8.15.4.

```powershell
pnpm install --frozen-lockfile
pnpm tauri:dev
```

## Validação e pacote

```powershell
pnpm build
pnpm -C apps/client test
cargo test --locked --release --manifest-path apps/client/src-tauri/Cargo.toml
pnpm audit
pnpm tauri:build
```

## Licença

O FluxShare é distribuído sob a [GPL-3.0-or-later](LICENSE). As fontes incluem suas [respectivas licenças](apps/client/public/brand).
