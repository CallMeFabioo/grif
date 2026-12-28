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
    title: "Grave só o pedaço que importa.",
    text: "O Grif grava uma área da tela e salva em GIF, no seu computador. É gratuito e fica na bandeja do Windows até você chamar.",
    download: "Baixar para",
    demo: "Demonstração: uma loja em que um clique coloca duas canecas no carrinho. Arraste para escolher a área e grave com os botões.",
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
    scene: {
      shop: "Loja",
      product: "Caneca azul",
      price: "R$ 45,00",
      quantity: "Quantidade: 1",
      add: "Adicionar",
      chat: "Conversa",
      complaint: ["Clico uma vez e", "entram duas."],
      request: "Me mostra?",
      message: "Mensagem",
      clock: "14:30",
    },
    hints: {
      ready: "Clique em Play ou arraste outra área.",
      selecting: "Solte para confirmar a área.",
      recording: "Gravando. Clique em Stop quando quiser.",
      paused: "O tempo parou. Play continua no mesmo GIF.",
      saved: "Pronto. Este é o trecho que você gravou.",
    },
    again: "De novo",
    close: "Fechar",
    figure: "Demonstração: {name}",
  },
};
