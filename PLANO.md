# Plano de implementação — Recorte GIF

Cada passo é um commit pequeno, que compila e passa nos testes (`cargo fmt --check`, `cargo check`, `cargo test`).
Base: `AGENTS.md` e `DESCOBERTAS.md`.

## Decisões padrão adotadas (podem ser trocadas depois)

| Tema | Padrão |
| --- | --- |
| Atalho | `ctrl+alt+g` (inicia seleção; durante a gravação, para) |
| FPS | 15 |
| Limites | 60 s de duração, região máx. 1920×1200 px físicos, fila de 8 frames / 64 MiB |
| Pasta de saída | `%USERPROFILE%\Videos\Recorte GIF` |
| Nome | `recorte-AAAAMMDD-HHMMSS.gif`, com sufixo `-2`, `-3`… se já existir |
| Início | logo após soltar o mouse e esconder o seletor (sem contagem regressiva) |
| Cursor | incluído por padrão |
| Configuração | `%APPDATA%\Recorte GIF\config.json` |

## Passos

Todos concluídos e commitados (ver `git log`). Cada um tem testes; a prova final é o passo 13.

1. ✅ **Esqueleto** — `git init`, `Cargo.toml` com Rune fixado na revisão `29aacb6…`, toolchain 1.99.1, janela mínima.
2. ✅ **Geometria** — espaços de coordenadas tipados (lógico, desktop físico, monitor físico), normalização do arraste, recorte aos bounds, rejeição de área vazia. Testes.
3. ✅ **Máquina de estados da sessão** — enum `Phase` (ocioso, selecionando, iniciando, gravando, finalizando, concluído, erro), `step(evento) -> efeitos`, identidade da sessão. Testes de transições e eventos atrasados.
4. ✅ **Timeline** — timestamps → durações em centésimos sem erro acumulado, frame pendente, duração até a parada. Testes.
5. ✅ **Saída** — nomes únicos, arquivo temporário, publicação sem sobrescrever, limpeza. Testes com falhas de arquivo.
6. ✅ **Codificador GIF** — worker com fila limitada (frames e bytes), quantização, escrita em temporário. Teste que decodifica o GIF gerado e confere tamanho, cores e duração.
7. ✅ **Captura Windows** — `windows-capture` por `HMONITOR`, recorte antes de sair do callback, frames próprios com timestamp, parada externa independente de novos frames. Modo CLI `--gravar-regiao` para testar sem interface.
8. ✅ **Seletor** — janela Rune sem bordas, topmost e com foco, cobrindo o monitor; arraste, máscara, dimensões, Esc. Testes headless.
9. ✅ **Indicador de gravação** — overlay não ativável, excluído da captura, com tempo e botão Parar.
10. ✅ **Controlador + atalho + bandeja** — integra tudo: atalho global, bandeja com menu, uma sessão por vez.
11. ✅ **Resultado** — janela com Abrir, Abrir pasta, Copiar arquivo.
12. ✅ **Configurações persistidas** — JSON; atalho, FPS, cursor, pasta.
13. ✅ **Prova ponta a ponta** — harness que abre uma janela-fixture com padrão conhecido, envia o atalho e o arraste por `SendInput`, para a gravação e verifica o GIF (dimensões, cores, duração, ausência de controles).

## Fora do MVP / próximos passos

- Seletor em todos os monitores ao mesmo tempo (hoje abre no monitor do cursor).
- Escolher pasta de saída pela interface (hoje via `config.json`).
- Paleta global/dithering e otimização por regiões alteradas para GIFs menores.
- Instalador, ícone do executável e assinatura de código.
