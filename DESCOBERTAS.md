# Investigação técnica — Grif

## 1. Objetivo

Criar um aplicativo Windows, em Rust e com interface Rune, que permita:

1. Acionar um atalho global configurável.
2. Selecionar uma região da tela com clique e arraste.
3. Gravar o que acontece dentro dessa região.
4. Encerrar pelo atalho ou por um controle visível.
5. Receber um GIF pronto para salvar ou compartilhar.

O aplicativo se chama **Grif** (GIF + Rust), nome escolhido em 13 de novembro de 2026. A pasta do projeto continua como `recorte-gif`.

## 2. Base e limites da investigação

- Data: 10 de novembro de 2026.
- Repositório consultado: `https://github.com/anomalyco/rune`.
- Clone local: `../rune`.
- Branch: `dev`.
- Commit observado: `29aacb6` — `Restore the enclosing scene clock on unwind`.
- O repositório estava sem alterações locais antes e depois da investigação.
- Foram lidos código-fonte, exemplos, manifestos, documentação e changelog do Rune, além da documentação das bibliotecas candidatas e da Microsoft.
- Não foram implementados protótipo, integração entre bibliotecas ou testes gráficos. A viabilidade é uma conclusão da análise, não uma validação de execução.
- Esta pasta inicialmente contém apenas este arquivo e `AGENTS.md`.

As versões mencionadas abaixo são as consultadas nessa data. A revisão e a compatibilidade exatas deverão ser confirmadas ao criar o manifesto.

## 3. Conclusão principal

**A proposta é viável com Rust + Rune, mas Rune é o framework de interface e shell nativo, não o mecanismo de captura e exportação GIF.**

Stack recomendada para a primeira prova de conceito:

| Camada | Tecnologia proposta | Situação |
| --- | --- | --- |
| Interface e shell | Rune | APIs verificadas no código; execução local pendente |
| Componentes | rune-kit | Inclui componente para registrar atalhos |
| Captura Windows | windows-capture 2.0.1 | Documentação consultada; integração pendente |
| Codificação GIF | gif 0.14.2 | Documentação consultada; integração pendente |
| Configurações | Arquivo local, por exemplo JSON com serde | Proposta, não decisão implementada |

Não foi identificada necessidade inicial de fork do Rune, backend remoto, WebView ou FFmpeg.

## 4. O que já existe no Rune

Todos os caminhos desta seção são relativos a `../rune`.

### 4.1 Atalhos globais

O backend Windows usa `RegisterHotKey` em uma janela somente de mensagens, pertencente à thread do event loop. A opção `MOD_NOREPEAT` evita disparos repetidos ao manter a combinação pressionada.

Existem:

- builder `App::global_shortcut`;
- registro em runtime com `AppHandle::register_shortcut`;
- remoção com `unregister_shortcut`;
- tratamento de conflito e combinações inválidas;
- registro virtual para testes headless;
- `rune_kit::ShortcutRecorder` e `ShortcutRecorderState` para a configuração pelo usuário.

Combinações reservadas pelo Windows podem falhar. O sistema não garante informar qual outro aplicativo ocupa um atalho. O código resolve a tecla física para virtual usando o layout atual e orienta registrar novamente quando o layout muda.

Referências:

- `crates/rune/src/shortcuts/windows.rs`
- `crates/rune/src/shortcuts/mod.rs`
- `crates/rune/src/shortcuts/README.md`

### 4.2 Processo sem janela e bandeja

`App::windowless()` permite iniciar sem janela e implica manter o aplicativo vivo. `keep_running()` permite preservar o host ao fechar a janela.

O Rune oferece `Tray`, `TraySpec`, `TrayIcon`, `TrayItem` e `TrayEvent`. O backend Windows usa `Shell_NotifyIcon` em uma thread própria. O callback da bandeja deve ser curto e encaminhar ações ao controlador/interface.

Não é necessário adicionar outra biblioteca de tray ou hotkeys antes de testar as APIs existentes.

Referências:

- `crates/rune/src/app.rs`
- `crates/rune/src/tray.rs`
- `crates/rune/src/tray/win32.rs`

### 4.3 Janelas, monitores e arraste

Há suporte para janelas independentes no mesmo event loop, inclusive com tipos de estado diferentes. As opções incluem transparência, ausência de bordas, topmost, visibilidade inicial, posição e tamanho físicos.

`Display` informa posição, tamanho, escala e identidade nativa. No Windows, a identidade contém o `HMONITOR`.

Os eventos de `Drag` incluem fases `Down`, `Move` e `Up`, posições locais, cancelamento e acesso ao ponto físico do desktop por `screen_point()` quando disponível.

A seleção em si ainda precisa ser construída: retângulo normalizado, máscara escura externa, dimensões e confirmação/cancelamento.

Referências:

- `crates/rune/src/window/spec.rs`
- `crates/rune/src/window/handle.rs`
- `crates/rune/src/el/handlers.rs`
- `examples/overlay/src/main.rs`
- `examples/launcher/src/main.rs`

### 4.4 Overlays e exclusão da captura

As opções incluem seleção de display, posicionamento fullscreen ou retangular, passagem de cliques, regiões interativas e exclusão de captura.

No Windows, o código implementa overlays com estilos como `WS_EX_NOACTIVATE`, `WS_EX_TOOLWINDOW` e `WS_EX_TOPMOST`. A exclusão usa `SetWindowDisplayAffinity` com `WDA_EXCLUDEFROMCAPTURE`.

O estado de suporte distingue solicitação aceita de garantia de exclusão. Precisaremos testar o arquivo capturado, não apenas o retorno da API.

Referências:

- `crates/rune/src/overlay/options.rs`
- `crates/rune/src/overlay/lifetime.rs`
- `crates/rune/src/platform/win32.rs`

### 4.5 Arquivos, clipboard e testes de interface

- O feature `native-file-dialog` disponibiliza diálogos nativos no Windows via rfd, incluindo salvamento.
- `ClipboardContent::with_files` permite copiar uma lista de arquivos. Isso não garante que qualquer aplicativo aceite colar um GIF animado.
- O runtime headless permite simular entrada, renderizar PNGs e inspecionar elementos.

Referências:

- `crates/rune/src/file_dialog.rs`
- `crates/rune/src/clipboard/content.rs`
- `crates/rune/src/clipboard/tx.rs`
- `examples/hello/src/main.rs`

## 5. Recursos parecidos que não resolvem a captura

### Exportação `--video`

O Rune consegue exportar seus próprios frames renderizados para demonstrações e testes. Isso não captura a área de trabalho nem outros aplicativos.

O código consultado aceita MP4, MOV e WebM e usa um processo FFmpeg. GIF não é um container aceito nessa ferramenta.

Referência: `crates/rune/src/tooling/record.rs`.

### `Recorder`

É um gravador de microfone, não um gravador de tela. A implementação nativa documentada é macOS; a documentação informa ausência de suporte de gravação no Windows.

### `Player`

A reprodução nativa de vídeo/áudio documentada também é macOS. Nas outras plataformas, a API reporta falha de suporte. Não planejar preview Windows supondo que `Player` reproduzirá o resultado.

Para preview animado futuro, uma opção é decodificar o GIF e alimentar `rune::Pixels` com o frame correspondente ao relógio de reprodução. Decodificação, descarte de frames e limites de cache serão responsabilidade do aplicativo.

Referência geral: `crates/rune/README.md`, seções de Pixels, Player e Recorder.

## 6. Bibliotecas complementares

### 6.1 windows-capture

Versão consultada: **2.0.1**. Licença informada: **MIT**.

A biblioteca oferece Windows Graphics Capture e suporte a DXGI Desktop Duplication. A API documenta captura de monitor/janela, cursor, timestamps e extração de pixels.

Pontos relevantes:

- `Monitor::from_raw_hmonitor` permite associar a captura ao monitor identificado pelo Rune.
- `Frame::buffer_crop(start_x, start_y, end_x, end_y)` permite obter o recorte.
- `Frame::timestamp` permite preservar o tempo da gravação.
- A frequência de updates não equivale a FPS constante garantido.
- `Frame` não é `Send` nem `Sync`. Não encaminhá-lo diretamente a outro worker.
- A API de início bloqueante do exemplo não deve rodar na thread da interface. Escolher um modo de execução e controle compatível e validar parada externa.

**Limite de privacidade e arquitetura:** a fonte é o monitor; o retângulo selecionado é extraído do frame. Apenas o recorte deverá seguir para armazenamento/codificação. Não afirmar que o sistema operacional captura exclusivamente o retângulo.

Começar com Windows Graphics Capture. Considerar DXGI como alternativa somente após testar uma limitação concreta, não como segundo backend obrigatório do MVP.

Fontes:

- https://docs.rs/windows-capture/2.0.1/windows_capture/
- https://docs.rs/windows-capture/2.0.1/windows_capture/frame/struct.Frame.html
- https://docs.rs/windows-capture/2.0.1/windows_capture/monitor/struct.Monitor.html
- https://github.com/NiiightmareXD/windows-capture

### 6.2 gif

Versão consultada: **0.14.2**. Licença informada: **MIT ou Apache-2.0**.

Oferece encoder/decoder em Rust, controle de repetição, frames, paletas e duração. Pode escrever em arquivo sem depender de um executável FFmpeg.

É a escolha inicial recomendada. Ainda será necessário definir quantização, composição/descarte, duração e estratégia de otimização.

Fonte: https://docs.rs/gif/0.14.2/gif/

### 6.3 gifski

Versão consultada: **1.34.0**. Licença informada: **AGPL-3.0-or-later**.

É uma alternativa voltada à qualidade da animação, mas sua adoção exige avaliar a licença e o modelo de distribuição do aplicativo. Não é a dependência padrão proposta.

Fonte: https://docs.rs/gifski/1.34.0/gifski/

## 7. Arquitetura proposta

```text
Atalho global / bandeja
          |
          v
Controlador da sessão
          |
          v
Janela Rune de seleção
          |
          v
Captura Windows + recorte
          |
          v
Frames próprios com timestamps
          |
          v
Fila limitada em quantidade e bytes
          |
          v
Worker GIF -> arquivo temporário
          |
          v
Finalização -> arquivo publicado -> resultado
```

Separação sugerida, sem necessidade inicial de múltiplos crates:

| Capacidade | Responsabilidade |
| --- | --- |
| Sessão | Estado, eventos, cancelamento e coordenação |
| UI | Seletor, indicador, configurações e resultado |
| Captura Windows | Monitor, cursor, frames, recorte e encerramento |
| GIF | Quantização, timeline, codificação e finalização |
| Configuração | Atalho, FPS, limites e pasta de saída |
| Saída | Nomes únicos, temporários, publicação e limpeza |

O controlador deve usar estados explícitos:

```text
Ocioso -> Selecionando -> Iniciando -> Gravando -> Finalizando -> Concluído
```

Cancelamento e erro devem ter transições definidas. Respostas assíncronas carregam identidade da sessão para que uma resposta atrasada não altere uma sessão nova.

Não registrar tempo, booleanos e handles opcionais independentes que permitam combinações inválidas, como sessão ociosa com captura ativa.

## 8. Riscos e decisões técnicas

### 8.1 Teclado do seletor

**Verificado:** os overlays não ativáveis do Rune reportam `nonactivating_keys: Unsupported` no Windows. O processamento de `request_keys` tem caminhos macOS/Linux, mas não Windows.

**Proposta:** usar uma janela normal sem bordas e topmost para o seletor, solicitando foco. Essa janela recebe `Esc`. Depois de confirmar, escondê-la e usar um overlay não ativável para o indicador de gravação.

Não registrar `Esc` globalmente durante toda a vida do aplicativo nem presumir que um `on_key` de overlay o receberá.

Referências:

- `crates/rune/src/overlay/input.rs`
- `crates/rune/src/overlay/lifetime.rs`
- `crates/rune/src/window/spec.rs`

### 8.2 Transparência, GPU e DirectComposition

O código exige DX12 com DirectComposition para compor corretamente os pixels transparentes de overlays Windows. O Rune seleciona um adaptador compatível e pode reportar indisponibilidade quando não consegue criar uma superfície translúcida.

É necessário testar em execução, especialmente em notebooks com GPU integrada e dedicada. Uma compilação Windows não comprova transparência, foco ou exclusão da captura.

Referências:

- `crates/rune/src/render/translucency.rs`
- `crates/rune/src/overlay/surface.rs`

### 8.3 Coordenadas e múltiplos monitores

Usar três espaços explicitamente identificados:

1. Pontos lógicos da interface.
2. Pixels físicos globais do desktop.
3. Pixels físicos locais ao monitor capturado.

Converter a seleção para pixels locais do monitor antes do recorte. Manter origens globais negativas sem aplicar escala novamente. Considerar arredondamento dos limites, escala fracionária e arraste em qualquer direção.

O MVP deve permitir escolher um monitor, mas uma região não atravessa monitores. Captura entre monitores requer composição e sincronização próprias.

A documentação de múltiplas janelas descreve enumeração inicial como snapshot. Não assumir que uma lista guardada na inicialização continuará válida após conexão/desconexão ou mudança de resolução. Validar o monitor ao iniciar cada sessão e tratar alterações durante a captura.

### 8.4 Memória e processamento

Exemplo de custo bruto:

```text
800 x 600 pixels x 4 bytes x 15 FPS x 30 segundos
= 864.000.000 bytes
≈ 824 MiB
```

Esse total não inclui texturas GPU, buffers intermediários nem overhead do encoder.

**Proposta:** codificar durante a captura em worker separado, mantendo apenas uma fila limitada e os frames necessários à temporização. Finalizar e publicar ao parar.

Definir:

- limites de resolução e duração;
- orçamento de bytes da fila;
- comportamento quando o encoder fica para trás;
- eventual redução de FPS/resolução, descarte controlado ou interrupção informada;
- limpeza do arquivo temporário em falha/cancelamento.

Não bloquear indefinidamente callbacks da captura ou a thread da interface. Caso uma estratégia streaming não entregue qualidade/desempenho adequados, avaliar spool limitado em disco em vez de acúmulo ilimitado na RAM.

### 8.5 Timeline e períodos estáticos

A ausência de um frame novo não significa ausência de tempo transcorrido. Um conteúdo parado por dois segundos deve permanecer por dois segundos no GIF.

É necessário:

- usar timestamps e normalizá-los para a sessão;
- preservar o intervalo entre o último frame e a parada;
- permitir parada em tela completamente estática;
- manter a timeline quando descartar frames;
- adaptar as durações à unidade de centésimos de segundo do GIF sem acumular erro desnecessário;
- tratar frames duplicados sem remover sua duração.

Uma estratégia possível é manter um frame pendente até conhecer sua duração e descarregá-lo ao chegar o seguinte ou ao parar. Ainda precisa ser implementada e medida.

### 8.6 Qualidade visual

GIF usa uma paleta de no máximo 256 cores por tabela. Gradientes, texto antialiasado e movimentos podem sofrer com quantização, dithering e variações entre paletas de frames.

Começar pela correção e medir qualidade/tamanho. Otimização por regiões alteradas, paleta consistente e ajustes de dithering podem vir depois; não são capacidades automaticamente resolvidas pela UI.

15 FPS é uma configuração inicial proposta, não promessa de capturar todas as mudanças transitórias da tela.

### 8.7 Controles fora do GIF

O seletor deve desaparecer antes de armazenar frames. O indicador deve solicitar exclusão e, quando possível, ficar fora da área selecionada.

Segundo a Microsoft, `WDA_EXCLUDEFROMCAPTURE` é suportado desde Windows 10 2004; em versões anteriores, comporta-se como `WDA_MONITOR`. A API depende de composição DWM e não é uma fronteira de segurança.

Testar o GIF final com os controles visíveis e conferir ausência de borda, máscara escura e botões.

Fonte: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity

### 8.8 Arquivos e clipboard

Salvar primeiro em temporário, finalizar com sucesso e só então disponibilizar o nome final. Evitar sobrescrever arquivos e definir cancelamento/limpeza, inclusive se houver falta de espaço.

Copiar uma imagem RGBA para o clipboard não preserva animação GIF. A primeira função de compartilhamento deve ser copiar o arquivo gerado. A compatibilidade de colagem será validada por aplicativo de destino.

## 9. MVP proposto

Primeira plataforma de validação: **Windows 11 x64**. Avaliar Windows 10 separadamente antes de anunciá-lo como suportado.

Incluído:

- Aplicativo residente na bandeja.
- Atalho global configurável e mensagem de conflito.
- Seleção por arraste em um único monitor por sessão.
- Esc para cancelar a seleção.
- Início após soltar o mouse e após esconder o seletor.
- Parada pelo mesmo atalho ou botão.
- 15 FPS como configuração inicial, com limites explícitos.
- Opção de incluir cursor.
- GIF salvo automaticamente em pasta configurada.
- Resultado com abrir arquivo, abrir pasta e copiar arquivo.

Fora do primeiro MVP:

- Editor de frames e timeline.
- Áudio e webcam.
- Seleção atravessando monitores.
- Upload, contas, sincronização ou backend.
- Exportação MP4/WebM e outros formatos.
- Suporte macOS/Linux.

Essas são recomendações de escopo, não requisitos adicionais já aprovados pelo usuário.

## 10. Sequência de implementação recomendada

### Etapa 1 — Preparar dependências e build

- Criar um projeto Cargo próprio nesta pasta.
- Definir a revisão Git completa de Rune/rune-kit e toolchain compatível.
- Confirmar ferramentas MSVC e Windows SDK.
- Resolver o sparse checkout do clone de referência apenas se necessário para builds locais dele e mediante autorização para essa alteração.
- Compilar uma janela mínima Rune no Windows.

### Etapa 2 — Prova de conceito vertical

- Registrar um atalho.
- Abrir seletor de um monitor.
- Confirmar/cancelar a região.
- Capturar alguns segundos com recorte correto.
- Parar inclusive sem novos frames.
- Gerar e abrir um GIF de duração correta.

Essa etapa deve preceder um painel extenso de configurações ou acabamento visual.

### Etapa 3 — Robustez

- Máquina de estados e identificação de sessão.
- Workers, limites de memória e política de saturação.
- Erros de captura/arquivo, cancelamento e limpeza.
- Repetidas sessões, troca de atalho e mudanças de monitor.
- Verificação da exclusão dos controles.

### Etapa 4 — Produto mínimo utilizável

- Bandeja e configurações persistidas.
- Indicador, resultado e copiar arquivo.
- Empacotamento, ícone e execução sem console.
- Avaliação de assinatura de código e comportamento do Windows na distribuição.

Não há estimativa de prazo validada nesta investigação.

## 11. Plano de validação

### Testes automatizáveis

- Transições de sessão e eventos fora de ordem.
- Conversão de coordenadas, origens negativas, escala e arraste invertido.
- Rejeição de áreas inválidas.
- Frames sintéticos, timestamps irregulares e pausas estáticas.
- Duração final, leitura do GIF gerado e composição de frames.
- Saturação de fila e orçamento de memória.
- Falhas de escrita, cancelamento e publicação do arquivo.
- Interações e estados da interface no runtime headless do Rune.

### Testes nativos Windows

- Atalho funcionando enquanto outro aplicativo está em foco.
- Conflito e substituição do atalho sem perder o binding anterior em falha.
- Esc cancelando o seletor.
- Transparência e topmost em execução real.
- Escalas 100%, 125%, 150% e 200%.
- Monitor secundário à esquerda/acima, com coordenadas negativas.
- Cursor incluído e excluído.
- Tela estática por vários segundos e parada imediata.
- Controles ausentes do GIF final.
- Repetidas gravações sem crescimento persistente de memória.
- Desconexão de monitor, mudança de resolução, bloqueio de sessão e falha do dispositivo gráfico.
- Comportamento com conteúdo protegido: informar limitação, sem tentar contorná-la.

## 12. Bloqueio local encontrado

O clone Rune está em sparse checkout com:

```text
crates
examples
themes
```

O `Cargo.toml` raiz inclui o membro `www/app`, mas seu manifesto não está presente no checkout.

Foi executado:

```powershell
cargo +1.99.0 metadata --no-deps --offline --format-version 1
```

O comando falhou porque não conseguiu ler `www/app/Cargo.toml`. Isso aconteceu antes de uma compilação; não comprova incompatibilidade do código com a toolchain utilizada para o diagnóstico.

O arquivo `rust-toolchain.toml` do Rune fixa **1.99.1**, com Clippy e rustfmt. A tentativa inicial de consultar o ambiente com `rustup show` acionou sincronização/download dessa toolchain e atingiu o timeout; isso não foi tratado como validação de build.

Não foram executados com sucesso `cargo check`, `cargo test`, exemplos nativos ou testes de captura. Não houve alteração nos arquivos do clone.

## 13. Dependência e manutenção

- Manter o aplicativo independente do workspace do Rune.
- Usar a origem Git correta; não confundir com outro crate chamado `rune` no registro.
- Fixar Rune e seus crates relacionados na mesma revisão completa de `dev`.
- Atualizar a revisão deliberadamente e repetir testes nativos críticos.
- A licença do Rune consultada é MIT; preservar avisos e verificar todas as dependências efetivamente incluídas no build.
- Não adotar `gifski` sem avaliação específica de licença.

## 14. Decisões ainda pendentes

- Nome definido em 13 de novembro de 2026: **Grif** (GIF + Rust).
- Revisão completa de Rune para a primeira implementação.
- Valores máximos de duração, resolução e memória.
- Pasta padrão e convenção dos nomes de saída.
- Comportamento exato de contagem regressiva e confirmação antes de gravar.
- Preview animado no MVP ou em etapa posterior.
- Política ao atingir limites ou perder o monitor.
- Licença do aplicativo, instalador e assinatura de distribuição.

**Próximo marco recomendado:** comprovar, no Windows real, o fluxo atalho → seleção → captura → parada → GIF, antes de expandir funcionalidades.
