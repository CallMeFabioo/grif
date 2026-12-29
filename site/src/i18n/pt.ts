import type { Copy } from "./types";

export const pt: Copy = {
  locale: "pt-BR",
  path: "/",
  other: { locale: "en", path: "/en/", label: "English" },
  title: "Grif: grave uma área da tela em GIF",
  description:
    "O Grif grava uma área da tela e salva em GIF no seu computador. Gratuito e de código aberto, para Windows 11 e Macs com chip Apple.",
  shareImage: "/share-pt.png",
  shareAlt: "Grif, com uma área da tela selecionada para gravar",
  skip: "Ir para o conteúdo",
  menuLabel: "Principal",
  menu: { features: "Recursos", shortcuts: "Atalhos", privacy: "Privacidade" },
  download: "Baixar",
  hero: {
    title: "Da tela para",
    end: "a conversa.",
    text: "Grave uma parte da tela em GIF. Corte o trecho e arraste o arquivo para o chat.",
    download: "Baixar para",
    other: "Versão para",
    demo: "Bonde à beira-mar. Use as setas para mover a seleção e Shift com as setas para redimensionar.",
  },
  sample: {
    title: "No tempo certo.",
    text: "Corte o começo, mude a velocidade ou segure o último quadro. O Grif salva uma cópia e preserva a gravação original.",
    free: "Gratuito e de código aberto.",
    filename: "passeio.gif",
    caption: "É esse o trecho?",
  },
  extras: {
    title: "Grava sempre do mesmo jeito?",
    items: [
      {
        name: "Áreas favoritas",
        text: "Salve até quatro áreas com as máscaras que você desenhou. Confirme a seleção quando for gravar de novo.",
      },
      {
        name: "Perfis de gravação",
        text: "Guarde a taxa de quadros, a duração máxima e as opções do cursor em um perfil. Troque de perfil antes de gravar.",
      },
      {
        name: "Cópia automática",
        text: "Ao salvar, abra a prévia, copie o arquivo para colar no chat ou faça as duas coisas.",
      },
      {
        name: "Organização de arquivos",
        text: "Renomeie a gravação ou mova o GIF para a Lixeira pelo próprio Grif.",
      },
      {
        name: "Linha de comando",
        text: "Informe a duração e as coordenadas em pixels de uma área de um único monitor para gravar sem abrir a interface.",
      },
    ],
  },
  groups: {
    record: {
      title: "Escolha a área.",
      lead: "O resto da tela fica de fora, e os controles também.",
    },
    show: { title: "Mostre cada passo.", lead: "Quem assiste vê onde você clicou." },
    edit: {
      title: "Acerte o tempo.",
      lead: "A edição salva outro arquivo e mantém o original.",
    },
    send: { title: "Mande.", lead: "A prévia abre assim que você para." },
  },
  features: {
    area: {
      name: "Uma área",
      text: "Arraste em volta do que interessa, em qualquer monitor.",
    },
    window: { name: "Uma janela", text: "Passe por cima para destacar e clique para escolher." },
    pause: { name: "Pausar no meio", text: "O tempo para e volta no mesmo GIF." },
    replay: {
      name: "O que acabou de acontecer",
      text: "Com o replay ligado, salve os últimos 10, 20 ou 30 segundos.",
    },
    mask: { name: "Cobrir um dado", text: "Desenhe uma máscara opaca antes de gravar." },
    halo: { name: "Halo no cursor", text: "Um círculo acompanha o ponteiro." },
    clicks: { name: "Anéis de clique", text: "Cada clique aparece na gravação." },
    keys: {
      name: "Atalhos na tela",
      text: "Mostra Ctrl+C, Ctrl+V e Ctrl+Z quando você usa.",
    },
    zoom: { name: "Zoom", text: "Aproxima a imagem de onde você clica." },
    trim: { name: "Cortar as pontas", text: "Puxe as alças ou digite o tempo exato." },
    speed: { name: "Mudar a velocidade", text: "De metade ao dobro." },
    idle: { name: "Encurtar a espera", text: "Reduza os trechos em que nada muda." },
    freeze: {
      name: "Segurar o fim",
      text: "O último quadro fica parado pelo tempo que você quiser.",
    },
    copy: {
      name: "Copiar ou arrastar",
      text: "Cole o arquivo na conversa ou arraste a prévia até lá.",
    },
    limit: {
      name: "Caber no limite",
      text: "O Grif tenta chegar a 2, 5, 10 MB ou ao valor que você pedir.",
    },
    recent: {
      name: "Achar de novo",
      text: "Os cinco últimos GIFs ficam no menu da bandeja.",
    },
  },
  shortcuts: {
    title: "Um atalho começa e termina.",
    lead: "Você pode trocar por outro.",
    rows: [
      { keys: ["Ctrl", "Alt", "G"], action: "Selecionar, começar e salvar" },
      { keys: ["E"], action: "Ajustar a área antes de gravar" },
      { keys: ["Shift"], drag: "e arrastar", action: "Manter a proporção 16:9" },
      { keys: ["Tab"], action: "Mandar a área para o próximo monitor, durante o ajuste" },
      { keys: ["Esc"], action: "Cancelar e descartar" },
    ],
    mac: "No Mac, o atalho é Control+Option+G.",
  },
  privacy: {
    title: "Suas gravações ficam com você.",
    text: "O Grif grava sem internet e não coleta dados de uso. A única conexão é com o GitHub, para procurar versões novas, e pode ser desligada.",
    source: "O código é aberto, com licença MIT.",
  },
  systems: {
    title: "Baixe o Grif",
    windows: {
      text: "Testado no Windows 11 de 64 bits. Não pede administrador. O SmartScreen pode avisar, porque o instalador ainda não tem uma assinatura que o Windows reconheça.",
      download: "Baixar .exe",
    },
    macos: {
      text: "Primeira versão, para Macs com chip Apple e macOS 15. Ainda não foi testada em telas Retina. Na primeira vez, libere em Privacidade e Segurança.",
      download: "Baixar .dmg",
    },
  },
  madeBy: "Feito por",
  notFound: {
    title: "Página não encontrada",
    text: "O endereço mudou ou nunca existiu.",
    back: "Ir para o início",
  },
  client: {
    playSample: "Reproduzir exemplo",
    pauseSample: "Pausar exemplo",
    record: "Gravar",
    pause: "Pausar",
    resume: "Continuar",
    stop: "Parar",
    reset: "Redefinir",
    save: "Baixar GIF",
    again: "De novo",
    busy: "Gerando…",
    error: "Não foi possível carregar a cena ou gerar o GIF. Tente novamente.",
    speed: "Velocidade",
    animate: "Reproduzir cena",
    freeze: "Pausar cena",
    hints: {
      ready: "Arraste a moldura ou desenhe outra área. Grave até 10 s da cena.",
      selecting: "Solte para confirmar a área.",
      recording: "Gravando só a cena do bonde. A gravação termina em até 10 s.",
      paused: "Gravação pausada. Continue no mesmo GIF ou pare para assistir.",
      saved: "Confira o trecho e escolha a velocidade antes de baixar.",
    },
    figure: "Demonstração: {name}",
  },
};
