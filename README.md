# Grif

Aplicativo residente para Windows 11: um atalho global abre um seletor de região; você arrasta,
grava o que acontece ali e encerra para obter um GIF. Rust + [Rune](https://github.com/anomalyco/rune),
captura por Windows Graphics Capture (`windows-capture`) e codificação com `gif`. Tudo local.

## Uso

```powershell
cargo run --release
```

1. O app fica na bandeja (ícone vermelho). Atalho padrão: **Ctrl+Alt+G**.
2. Pressione o atalho com o cursor no monitor desejado: a tela escurece levemente (o conteúdo continua visível, ao vivo).
3. Arraste para selecionar a área (Esc cancela). Ao soltar, a gravação começa.
4. Durante a gravação a moldura vermelha da área e o botão **■ Parar** ficam na tela (fora do GIF;
   o mouse continua clicando normalmente dentro da área). Pare com o mesmo atalho ou com o botão;
   **Esc** descarta a gravação sem gerar GIF.
5. A janela de resultado toca a prévia do GIF e mostra dimensões, duração e tamanho, com
   **Copiar arquivo**, **Abrir** e **Mostrar na pasta**.

GIFs vão para `%USERPROFILE%\Videos\Grif` com nomes `grif-AAAAMMDD-HHMMSS.gif`
(sem sobrescrever). Configurações (atalho, FPS, cursor, duração máxima) pelo menu da bandeja
→ **Configurações…**, salvas em `%APPDATA%\Grif\config.json`.
Instalações anteriores continuam usando `%APPDATA%\Recorte GIF\config.json` quando
esse arquivo existe e ainda não há configuração do Grif, preservando as preferências.

Gravação sem interface, útil para diagnóstico:

```powershell
grif --gravar-regiao X,Y,LARGURA,ALTURA --segundos 3 [--saida PASTA] [--fps 15] [--sem-cursor]
```

## Arquitetura

| Módulo | Responsabilidade |
| --- | --- |
| `session` | Máquina de estados (ocioso → selecionando → iniciando → gravando → finalizando → concluído/erro), `SessionId` em toda resposta assíncrona |
| `geometry` | Pontos lógicos, pixels do desktop e pixels do monitor; normalização e limites |
| `timeline` | Timestamps → atrasos em centésimos sem erro acumulado; tela estática dura até a parada |
| `pipeline` | Timeline → fila limitada por bytes → encoder → temporário → publicação; nunca bloqueia a captura |
| `encoder` | Worker GIF (NeuQuant por frame) |
| `output` | Temporário `.part`, nome único sem sobrescrever, limpeza de órfãos |
| `capture` | WGC por `HMONITOR`, recorte no callback, parada pelo relógio (QPC) e não por frame novo |
| `ui/*` | Seletor, indicador (overlay excluído da captura), resultado com prévia animada e configurações |
| `ui/kit` | Peças no estilo do [Hex](https://github.com/anomalyco/hex) sobre `rune-kit` + tema OpenCode |
| `app` | Controlador: executa os efeitos da sessão, atalho, bandeja e janelas |

## Testes

```powershell
cargo fmt --check; cargo clippy --all-targets; cargo test
```

Os testes unitários e headless (Rune) cobrem estados, coordenadas, timeline, fila, arquivos,
encoder (decodificando o GIF gerado) e as interações das janelas.

Revisão visual com o renderer real do Rune (configurações, resultado, erro; `--theme light` também):

```powershell
$env:GRIF_SNAP="result"; cargo run --example snap -- --snap proof/ui/result.png
```

### Prova ponta a ponta no Windows real

```powershell
cargo build; cargo build --examples
target\debug\examples\e2e.exe            # ou: cargo build --release; ...\e2e.exe --release
```

**Move o mouse e pressiona teclas por ~1 minuto: não use o computador enquanto roda.**
Ele abre uma janela-fixture com cores conhecidas, dirige o app com `SendInput` (atalho, arraste,
Esc, clique no Parar, configurações) e decodifica cada GIF conferindo dimensões, cores, duração e
ausência de pixels estranhos. O relatório fica em `proof/e2e/RELATORIO.md` (fora do git).

## Limitações conhecidas

- Uma região dentro de um único monitor por sessão; o seletor abre no monitor do cursor.
- Testado em Windows 11 x64 com dois monitores 1920×1080 a 100%. Outras escalas precisam de teste manual.
- A exclusão do indicador depende de `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004+), que não é uma
  fronteira de segurança.
- "Copiar arquivo" copia o arquivo; colar como GIF animado depende do aplicativo de destino.
