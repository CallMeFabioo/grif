# Recorte GIF

Aplicativo desktop para Windows: um atalho global personalizável abre um seletor de região da tela; o usuário seleciona a área, grava suas interações e encerra para obter um GIF.

## Estado do projeto

- Esta pasta contém apenas instruções e a investigação inicial. Ainda não há aplicação, manifesto Cargo, testes ou pipeline de build.
- Leia `DESCOBERTAS.md` antes de implementar. Ele distingue capacidades verificadas no código, propostas de arquitetura e validações pendentes.
- O nome `Recorte GIF` é provisório.

## Escopo e stack

- Plataforma inicial: Windows, com primeira validação em Windows 11 x64. Não prometer suporte a Windows 10 antes de testá-lo.
- Linguagem: Rust.
- Interface: Rune, da Anomaly (`https://github.com/anomalyco/rune`), com `rune-kit` quando necessário.
- Candidatas para integração, ainda não testadas juntas: `windows-capture` para captura e `gif` para codificação.
- Não introduzir Electron, Tauri, WebView, backend remoto ou FFmpeg sem uma necessidade discutida com o usuário.
- O aplicativo deve funcionar localmente; não enviar capturas, GIFs ou telemetria para serviços externos sem autorização explícita.

## Dependência Rune

- O clone de referência está em `../rune`. Consultá-lo para entender APIs; não modificá-lo como parte implícita de uma mudança neste aplicativo.
- Ao criar o manifesto, consumir Rune e os crates relacionados pela mesma revisão Git fixa de `dev`; não usar uma branch flutuante como dependência de produção.
- O nome `rune` também existe no registro de crates para outro projeto: usar a origem Git correta.
- Evitar fork ou alterações no framework inicialmente. Se uma limitação realmente bloquear o produto, apresentar evidências e opções antes de alterar o clone.
- O clone consultado está em sparse checkout e seu workspace referencia `www/app`, ausente no checkout inicial. Não confundir esse problema local com um erro do aplicativo.

## Arquitetura e comportamento

- Separar interface, controlador da sessão, captura Windows, codificação GIF e persistência de configurações.
- Preferir módulos por capacidade; não criar abstrações multiplataforma especulativas.
- Modelar as fases com um enum explícito: ocioso, selecionando, iniciando, gravando, finalizando, concluído e erro. Cada variante carrega somente seus dados válidos.
- Impedir sessões simultâneas. Identificar a sessão nas respostas assíncronas para ignorar eventos atrasados de sessões anteriores.
- Manter operações pesadas e codificação fora da thread da interface. Usar canais com limites de capacidade e orçamento de bytes.
- A captura e sua parada não podem depender do redraw da interface nem da chegada do próximo frame.
- No Windows, os overlays não ativáveis do Rune não recebem foco de teclado. Para o seletor, preferir janela normal sem bordas, topmost e com foco; reservar overlays não ativáveis para o indicador de gravação.
- Esconder o seletor antes de persistir frames. Solicitar exclusão da captura para controles próprios e verificar o resultado real.
- Limitar o MVP a uma região dentro de um monitor por sessão. Não implementar composição entre monitores sem ampliar explicitamente o escopo.

## Coordenadas, frames e memória

- Distinguir pontos lógicos da interface, pixels físicos globais do desktop e pixels físicos locais ao monitor.
- Aceitar origens negativas de monitores e escalas diferentes. Não aplicar escala à origem física global do monitor.
- Normalizar o retângulo para qualquer direção de arraste, limitar aos bounds do monitor e rejeitar área vazia.
- Associar o monitor à captura por identidade nativa (`HMONITOR`), não pela ordem da enumeração ou pelo nome.
- Recortar antes de armazenar ou codificar; não persistir o monitor inteiro quando a seleção cobre apenas parte dele.
- Não enviar frames emprestados da API de captura entre threads. Extrair pixels próprios e timestamp, respeitando formato de cor e stride.
- Não acumular toda a gravação em RGBA na RAM. Definir limites de resolução, duração, fila e armazenamento temporário.
- Preservar duração real: períodos estáticos, frames descartados e o intervalo até o comando de parar não podem acelerar o GIF.
- Tratar a redução para paleta GIF, duração dos frames e descarte/composição de frames explicitamente.

## Arquivos, privacidade e licenças

- Escrever resultados em arquivo temporário e publicar o GIF final somente após finalização bem-sucedida. Definir limpeza e recuperação em erro/cancelamento.
- Não sobrescrever gravações existentes sem autorização; gerar nomes únicos.
- Não registrar conteúdo de tela ou frames em logs. Não versionar gravações pessoais, arquivos temporários ou dumps.
- Para copiar o resultado, distinguir copiar o arquivo de copiar uma imagem estática. A aceitação de GIF animado depende do aplicativo de destino.
- Verificar licenças antes de adicionar dependências. `gifski` foi identificado com licença AGPL e não é a escolha padrão.

## Desenvolvimento e validação

- Primeira implementação: prova de conceito vertical, do atalho ao GIF, antes de investir em editor ou acabamento de configurações.
- Critérios principais: seleção correta, cancelamento com Esc, parada em tela estática, GIF com duração correta, controles fora da gravação e memória limitada.
- Testar a máquina de estados, conversões de coordenadas, timestamps, limites de filas e falhas de arquivo sem depender de captura real.
- Usar o runtime headless do Rune para testar a interface; isso não substitui testes nativos de foco, hotkeys, composição e captura no Windows.
- Testar manualmente escalas 100%, 125%, 150% e 200%, monitor secundário com origem negativa, conflitos de atalho e repetidas sessões.
- Quando houver projeto Cargo, executar `cargo fmt --check`, `cargo check` e `cargo test`; acrescentar Clippy conforme o projeto amadurecer.
- Informar exatamente o que foi executado, o que passou e o que está bloqueado. Nunca apresentar análise estática ou metadados do Cargo como build ou teste gráfico bem-sucedido.
- Manter mudanças pequenas e não alterar arquivos ou dependências fora do escopo autorizado.
