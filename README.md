<img src="docs/images/fluxshare.jpg" width="100%" alt="FluxShare 3.0 para Windows">

# FluxShare

**Compartilhe arquivos e pastas por link ou QR Code. Quem recebe só precisa do navegador.**

[**Baixar para Windows x64**](https://github.com/GlxV/fluxshare/releases/download/v3.0.0/FluxShare_3.0.0_x64-setup.exe) · [Versão portátil](https://github.com/GlxV/fluxshare/releases/latest/download/FluxShare.exe) · [Como usar](#como-usar) · [Histórico de versões](CHANGELOG.md)

| No seu computador | No navegador de quem recebe |
|:---:|:---:|
| [![Tela do FluxShare com o gato dormindo e a área para soltar arquivos](docs/images/enviar.png)](docs/images/enviar.png) | [![Página de download com prévia da imagem Soneca.png e botão Baixar arquivo](docs/images/baixar.png)](docs/images/baixar.png) |

## Como usar

1. **Arraste os arquivos** para a janela do FluxShare ou escolha uma pasta. O app prepara um ZIP temporário para cada pasta. Reserve espaço em disco para essa cópia.
2. **Escolha a conexão.** Use **Internet** para enviar a distância ou **Rede local** se os dois dispositivos estiverem na mesma rede de confiança.
3. **Clique em Criar link.** Quando a página estiver online, copie o link ou mostre o QR Code. Se definiu uma senha, envie-a por outro canal.

**Mantenha o FluxShare aberto até o download terminar.** Os arquivos saem do seu computador. Ao encerrar a sessão pelo painel, o app desliga o servidor e fecha o túnel.

### Internet ou rede local?

| Internet | Rede local |
| --- | --- |
| O FluxShare baixa e verifica o `cloudflared` quando necessário. O link público passa por um túnel da Cloudflare. | O link usa o IPv4 privado do computador e funciona sem `cloudflared`. A conexão usa HTTP sem criptografia. |
| Após uma reconexão, o endereço pode mudar. | Se o link não abrir, verifique o firewall e se uma VPN mudou a rota da conexão. |

### Acesso e limites

Antes de criar o link, abra **Acesso e limites** para definir senha, prazo em minutos, quantidade de downloads e velocidade total de envio em KiB/s. Deixe o campo de limite vazio ou em zero para desativá-lo.

**Quer enviar dez fotos com um único download?** Selecione a pasta com as fotos e defina o limite como 1. O ZIP conta como um arquivo. Se selecionar as fotos individualmente, cada uma conta como um download.

<details>
<summary><strong>Como saber se a outra pessoa terminou de baixar?</strong></summary>

**Envio concluído** indica que o servidor entregou os dados à camada HTTP. O navegador ainda pode estar gravando o arquivo. Quando a opção **Salvar como** está disponível, o navegador também informa quando termina de gravar. Essa confirmação vem do navegador e não comprova que o arquivo continua no dispositivo.

- **Acessos** contam aberturas e recargas da página. Uma pessoa pode gerar vários acessos.
- **Tráfego** soma os dados enviados em downloads e prévias, inclusive repetições. Exclui cabeçalhos e outros aplicativos.
- O painel mostra até 200 transferências recentes. O histórico local guarda até 100 sessões com nomes, horários e totais. As notificações são opcionais.

</details>

<details>
<summary><strong>Quando o prazo começa? Posso retomar um download?</strong></summary>

O prazo começa quando o FluxShare confirma que a página está acessível. No modo Internet, ele verifica tanto o endereço local quanto o público. Se o domínio novo ainda não resolver, o app pode consultar o DNS da Cloudflare via HTTPS. A consulta envia apenas o domínio, sem o caminho privado, e preserva o DNS do sistema.

Downloads nativos aceitam HTTP Range. Para retomar, o navegador precisa reutilizar o mesmo endereço com o mesmo ticket enquanto a sessão estiver ativa. Clicar de novo inicia outro download. O servidor conta uma vez só os trechos sobrepostos de um mesmo ticket.

Com limite de downloads, o app desativa as prévias e reserva uma vaga por envio em andamento. Ao atingir o limite, bloqueia novos downloads e aguarda seis segundos pelas confirmações antes de encerrar.

</details>

<details>
<summary><strong>Preferências, idiomas e atualizações</strong></summary>

O app salva as preferências neste computador. A senha vale para a seleção atual e fica fora do histórico. Pelo menu do Explorador de Arquivos, você pode preparar uma seleção e criar o link depois.

Em **Ajustes**, escolha **Português (Brasil)** ou **English**. A página de download usa inglês quando o idioma do navegador começa com `en` e português nos demais casos.

O FluxShare procura [atualizações](https://github.com/GlxV/fluxshare/releases) ao abrir e a cada 12 horas. Ele verifica a assinatura e instala a atualização ao fechar. Você pode desativar essa opção em **Ajustes**.

</details>

## Desenvolvimento

<details>
<summary><strong>Executar, testar e gerar o instalador</strong></summary>

Use Windows 10 ou 11 x64 com WebView2, ferramentas C++ MSVC, Rust estável, Node 22.12+ e pnpm 8.15.4.

**Executar o app**

```powershell
pnpm install --frozen-lockfile
pnpm tauri:dev
```

**Validar e gerar o pacote**

```powershell
pnpm build
pnpm -C apps/client test
cargo test --locked --release --manifest-path apps/client/src-tauri/Cargo.toml
pnpm audit
pnpm tauri:build
```

</details>

[GPL-3.0-or-later](LICENSE) · [Barlow Condensed](apps/client/public/brand/barlow-condensed-LICENSE.txt) · [IBM Plex Mono](apps/client/public/brand/ibm-plex-mono-LICENSE.txt)
