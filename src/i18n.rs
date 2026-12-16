//! UI text in one table, pt-BR or English by the system's language (`LC_ALL`, `LC_MESSAGES`, `LANG`, else the OS's
//! preferred languages: `pick`), like the web's `t("Fechar")`: the Portuguese text is the key, `tr` gives it back or
//! its English. Words from the web's copy (web/features/home/copy.ts, composer, people, files).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// (pt-BR, English)
const TABLE: &[(&str, &str)] = &[
    ("ocultar", "hide"),
    // a bot's line (web BotTag.svelte, messageAuthor) and who types in the thread (web composer/typing.ts typingLine)
    ("Mensagem enviada por um bot", "Message sent by a bot"),
    ("{name} está digitando…", "{name} is typing…"),
    ("{a} e {b} estão digitando…", "{a} and {b} are typing…"),
    ("Várias pessoas estão digitando…", "Several people are typing…"),
    // the Inbox's briefing (web application/briefing.ts + copy.ts, Pamela's Inbox v2): the phrase bank, the summary's
    // fragments, the date line, the zero state and the key hints
    ("Zerado. Pode desligar, sério.", "All clear. Log off, really."),
    ("Zerado. Até amanhã.", "All clear. See you tomorrow."),
    ("Zerado. Vai pegar um café ☕", "All clear. Go grab a coffee ☕"),
    ("Zerado. Aproveita o respiro.", "All clear. Enjoy the break."),
    ("Ainda por aqui? Só 1 é urgente.", "Still here? Just 1 is urgent."),
    ("Tarde, mas 1 é urgente.", "Late, but 1 is urgent."),
    ("Ainda por aqui? {n} são urgentes.", "Still here? {n} are urgent."),
    ("Ainda por aqui?", "Still here?"),
    ("Tarde, mas {n} são urgentes.", "Late, but {n} are urgent."),
    ("Tarde, mas tem urgência.", "Late, but one is urgent."),
    ("Segunda! Sobrou 1 da sexta.", "Monday! 1 left from Friday."),
    ("Segunda. Só 1 pra começar.", "Monday. Just 1 to start."),
    ("Segunda! Sobraram {n} da sexta.", "Monday! {n} left from Friday."),
    ("Segunda! Sobrou coisa da sexta.", "Monday! Some left from Friday."),
    ("Segunda. {n} pra começar.", "Monday. {n} to start with."),
    ("Segunda. Bora começar.", "Monday. Let's start."),
    ("Fecha {n} e o fim de semana é seu.", "Clear {n}, the weekend is yours."),
    ("Fecha e o fim de semana é seu.", "Clear these, then it's weekend."),
    ("Sexta! Só {n} e pronto.", "Friday! Just {n} and done."),
    ("Sexta! Quase lá.", "Friday! Almost there."),
    ("{name} precisa de você.", "{name} needs you."),
    ("Tem gente precisando de você.", "Someone needs you."),
    ("{name} está te esperando.", "{name} is waiting on you."),
    ("Tem gente te esperando.", "Someone is waiting on you."),
    ("Dia cheio: {n} pedidos.", "Busy day: {n} requests."),
    ("Dia cheio hoje.", "Busy day today."),
    ("{n} pedidos. Um de cada vez.", "{n} requests. One at a time."),
    ("Só 1 coisa. Moleza.", "Just 1 thing. Easy."),
    ("Só 1 coisa te esperando.", "Just 1 thing waiting on you."),
    ("{n} te esperando. Uma é rapidinha.", "{n} waiting on you. One is quick."),
    ("{n} te esperando.", "{n} waiting on you."),
    ("{n} pedidos. Um é num clique.", "{n} requests. One is one click."),
    ("{n} pedidos.", "{n} requests."),
    ("{n} te esperando. Uma por vez.", "{n} waiting. One at a time."),
    ("{n} pedidos pra você.", "{n} requests for you."),
    ("seu agent espera você em {thread}", "your agent is waiting for you in {thread}"),
    ("seu agent espera você", "your agent is waiting"),
    ("seu agent perguntou algo em {thread}", "your agent asked something in {thread}"),
    ("seu agent perguntou algo", "your agent asked something"),
    ("{name} te chamou em {thread}", "{name} called you in {thread}"),
    ("{name} te chamou", "{name} called you"),
    ("alguém te chamou em {thread}", "someone called you in {thread}"),
    ("alguém te chamou", "someone called you"),
    ("{thread} espera seu ok", "{thread} waits for your ok"),
    ("{a} e {b} esperam seu ok", "{a} and {b} wait for your ok"),
    ("{a} e {b} dão pra fechar", "{a} and {b} are ready to close"),
    ("tem tarefa pra aprovar", "a task waits for your ok"),
    ("{thread} dá pra fechar", "{thread} is ready to close"),
    ("uma thread dá pra fechar", "a thread is ready to close"),
    ("{a} e {b}", "{a} and {b}"),
    ("Domingo", "Sunday"),
    ("Segunda", "Monday"),
    ("Terça", "Tuesday"),
    ("Quarta", "Wednesday"),
    ("Quinta", "Thursday"),
    ("Sexta", "Friday"),
    ("Sábado", "Saturday"),
    ("Nada te esperando. O que anda sem você fica em Todas.", "Nothing waiting on you. What moves without you is under All."),
    // the Inbox's filter (inbox.rs `Filter`); "Todas" is below
    ("Pendentes", "Pending"),
    ("Concluídas", "Done"),
    ("Tudo em dia", "All caught up"),
    ("Nada espera você agora. As outras conversas ficam em Todas.", "Nothing is waiting on you. Your other conversations are under All."),
    ("Nenhuma conversa por aqui", "No conversations here"),
    ("Nada concluído ainda", "Nothing done yet"),
    ("As threads que você concluir aparecem aqui.", "Threads you close show up here."),
    ("Não foi possível carregar as concluídas.", "Couldn't load the done ones."),
    ("As {n} concluídas mais recentes", "The {n} most recent done"),
    ("Se chegar algo, aparece aqui.", "If something comes in, it shows up here."),
    ("+1 marcado na lista", "+1 marked in the list"),
    ("+{n} marcados na lista", "+{n} marked in the list"),
    ("anda na lista", "move in the list"),
    ("abre", "open"),
    ("volta pra cá", "back here"),
    ("Pedido pra você", "A request for you"),
    ("notas, rascunhos e lembretes", "notes, drafts and reminders"),
    // the top bar's sidebar toggle (◧, ⌘\)
    ("Fechar barra lateral", "Close sidebar"),
    ("Abrir barra lateral", "Open sidebar"),
    // composer: unsent messages, errors, drafts (web composer/model.ts composerError, Message.svelte, OrphanDrafts)
    // composer: the formatting shortcuts' hints (markdownShortcuts.ts shortcutHints) and an upload's retry
    ("Negrito", "Bold"),
    ("Itálico", "Italic"),
    ("Sublinhado", "Underline"),
    ("Riscado", "Strikethrough"),
    ("Código", "Code"),
    ("Citação", "Quote"),
    ("Bloco de código", "Code block"),
    ("Link", "Link"),
    ("O upload não foi confirmado. Confira os arquivos antes de tentar novamente.", "The upload was not confirmed. Check the files before trying again."),
    ("O upload falhou. Tente novamente.", "The upload failed. Try again."),
    ("enviando…", "sending…"),
    ("Não enviada", "Not sent"),
    ("A sala não confirmou o envio.", "The room didn't confirm the message."),
    ("Você não tem acesso a esta sala.", "You don't have access to this room."),
    ("Sem conexão. Seu rascunho foi mantido.", "No connection. Your draft was kept."),
    ("Sem conexão com o servidor. Tente de novo.", "Can't reach the server. Try again."),
    ("Sem conexão com o servidor", "Can't reach the server"),
    ("Não consegui abrir a sala. Tentando de novo…", "Couldn't open the room. Trying again…"),
    ("A mensagem pode ter no máximo 4000 caracteres.", "A message can have at most 4000 characters."),
    // a text over 4000 characters goes as a file (composer::long_text_file): the hint under the box, the file's name
    ("Vai como arquivo .md", "Will be sent as a .md file"),
    ("mensagem.md", "message.md"),
    ("Anexe no máximo 10 arquivos por mensagem.", "Attach at most 10 files per message."),
    ("Espere os anexos terminarem ou remova-os.", "Wait for the attachments to finish or remove them."),
    ("A mensagem não está mais disponível. Cancele a resposta para continuar.", "The message is no longer available. Cancel the reply to continue."),
    ("A sala recusou esta mensagem. Seu rascunho foi mantido.", "The room refused this message. Your draft was kept."),
    ("A mensagem está vazia.", "The message is empty."),
    ("O tópico não está mais disponível. Seu rascunho foi mantido.", "The thread is no longer available. Your draft was kept."),
    ("Não enviei: parece {reason}. Segredo não entra na sala, nem pra você nem pros agents. Manda por um canal seguro.", "Not sent: it looks like {reason}. Secrets don't go in the room, not for you nor for the agents. Send it through a safe channel."),
    ("Arquivo maior que o limite: 10MB, ou 50MB para áudio.", "File over the limit: 10MB, or 50MB for audio."),
    ("Arquivo vazio.", "Empty file."),
    ("Rascunhos de conversas removidas", "Drafts of removed conversations"),
    ("Revisar rascunho", "Review draft"),
    ("A conversa original não está disponível. Copie ou descarte este rascunho local. Nada será enviado ou movido. Descartar não desfaz um upload ou uma mensagem já enviada.", "The original conversation is not available. Copy or discard this local draft. Nothing will be sent or moved. Discarding does not undo an upload or a message already sent."),
    ("Copiar", "Copy"),
    ("Descartar rascunho", "Discard draft"),
    // rail folders (web app-navigation/RailFolder, FolderMenu, FolderSettings, RoomMenu's Mover)
    ("Pasta", "Folder"),
    ("{n} sala", "{n} room"),
    ("{n} salas", "{n} rooms"),
    ("Marcar pasta como lida", "Mark folder as read"),
    ("Configurações da pasta…", "Folder settings…"),
    ("Configurações da pasta", "Folder settings"),
    ("Mover", "Move"),
    ("Para cima", "Up"),
    ("Para baixo", "Down"),
    ("Fechar todas as pastas", "Close all folders"),
    ("Nova pasta", "New folder"),
    ("Tirar da pasta", "Remove from folder"),
    ("Cor", "Color"),
    ("Sem cor", "No color"),
    ("Azul", "Blue"),
    ("Verde", "Green"),
    ("Amarelo", "Yellow"),
    ("Laranja", "Orange"),
    ("Rosa", "Pink"),
    ("Roxo", "Purple"),
    ("Não deu pra salvar o rail: {e}", "Could not save the rail: {e}"),
    ("Não deu pra salvar a pasta: {e}", "Could not save the folder: {e}"),
    // the foot's agent picker (web agents/roomCopy.ts, AgentFoot)
    ("Seus agents nesta sala", "Your agents in this room"),
    ("{name} nesta sala", "{name} in this room"),
    ("Adicionar agent", "Add agent"),
    ("Outras formas de conectar", "Other ways to connect"),
    ("Máquina", "Machine"),
    ("em breve", "soon"),
    ("não instalado", "not installed"),
    ("Nenhum computador com o app deco.chat ainda.", "No computer with the deco.chat app yet."),
    ("Adicionar", "Add"),
    ("Limites", "Limits"),
    ("Tema deco.chat no Herdr", "deco.chat theme in Herdr"),
    ("Clique pra usar o layout deco no app Herdr.", "Click to use the deco layout in the Herdr app."),
    ("Remover", "Remove"),
    ("Você já tem um agent com esse nome.", "You already have an agent with this name."),
    ("Use letras minúsculas, números e -.", "Use lowercase letters, digits and -."),
    ("Não deu certo. Tente de novo.", "That did not work. Try again."),
    ("offline", "offline"),
    ("online", "online"),
    ("pausado", "paused"),
    ("Abrindo o Claude Code…", "Opening Claude Code…"),
    ("Computador", "Computer"),
    ("Nuvem", "Cloud"),
    ("Sessão", "Session"),
    ("copiar setup", "copy setup"),
    ("copiar prompt", "copy prompt"),
    ("ligar aqui", "turn on"),
    ("configurar", "set up"),
    ("Copiado", "Copied"),
    ("Copiar código", "Copy code"),
    ("Conectar outro", "Connect another"),
    ("Ouvindo nesta sala", "Listening in this room"),
    ("um sandbox desta sala já usa esse nome: renomeie", "a sandbox in this room has this name: rename it"),
    // "Adicionar agent" (web agents/AgentAddWizard.svelte, roomCopy.ts wiz*)
    ("Passo {n} de 2", "Step {n} of 2"),
    (
        "Escolha o agent e o computador onde ele roda. Cada computador mostra os agents instalados nele.",
        "Pick the agent and the computer it runs on. Each computer shows the agents installed on it.",
    ),
    ("Dê um nome", "Give it a name"),
    ("É o @ dele em todas as salas. Ele já começa ligado nesta sala.", "It is its @ in every room. It starts on in this room."),
    ("visto {ago}", "seen {ago}"),
    ("Abra o app deco.chat nele para usar.", "Open the deco.chat app on it to use it."),
    ("Nenhum agent encontrado", "No agent found"),
    ("Instale o Claude Code ou o Codex neste computador e ele aparece aqui.", "Install Claude Code or Codex on this computer and it shows up here."),
    ("Atualize o app deco.chat neste computador para ver os agents instalados.", "Update the deco.chat app on this computer to see its agents."),
    ("Outro computador, uma sessão aberta ou a nuvem", "Another computer, an open session or the cloud"),
    ("Ele ouve esta sala e responde quando alguém chama.", "It listens to this room and answers when someone calls it."),
    ("Com o computador ligado", "While your computer is on"),
    ("Cole num agent já aberto", "Paste into an agent already open"),
    ("24h · cerca de US$0,13/h", "24/7 · about US$0.13/h"),
    (
        "Instale o app deco.chat em outra máquina. Ela aparece no passo 1 com os agents dela.",
        "Install the deco.chat app on another machine. It shows up in step 1 with its agents.",
    ),
    (
        "Cole em qualquer Claude Code, dentro da pasta do projeto. Ele entra nesta sala e fica ouvindo até você fechar o terminal.",
        "Paste into any Claude Code, inside the project folder. It joins this room and listens until you close the terminal.",
    ),
    (
        "Seu Claude rodando na nuvem, com uma máquina por sala. Roda no seu freestyle.sh; pausado, só o disco.",
        "Your Claude running in the cloud, one machine per room. It runs on your freestyle.sh; paused, only the disk.",
    ),
    ("Copiar setup", "Copy setup"),
    ("Ligar aqui", "Turn on here"),
    ("Copiar prompt", "Copy prompt"),
    ("Configurar", "Set up"),
    ("Adicionando…", "Adding…"),
    // the menu bar (tray.rs) and the foot's update row (web user-center/UpdateRow.svelte)
    // the menu bar panel (panel.rs)
    ("mensagem em 14 dias", "message in 14 days"),
    ("mensagens em 14 dias", "messages in 14 days"),
    ("hoje {n}", "today {n}"),
    ("nas salas guardadas neste computador", "in the rooms kept on this computer"),
    ("Contando…", "Counting…"),
    ("{n} agent trabalhando", "{n} agent working"),
    ("{n} agents trabalhando", "{n} agents working"),
    ("Esperando você", "Waiting on you"),
    ("Sua thread aberta", "Your open thread"),
    ("Salas recentes", "Recent rooms"),
    ("Nenhuma sala ainda", "No rooms yet"),
    ("Abrir o deco.chat", "Open deco.chat"),
    ("agent de {name}", "{name}'s agent"),
    ("Sair", "Quit"),
    ("Nova versão", "New version"),
    ("Clique pra atualizar", "Click to update"),
    // the menu built here (tray_menu.rs: the CLI's menuCore words, trayWords)
    ("Entrar no deco.chat…", "Sign in to deco.chat…"),
    ("Os agents desta máquina estão desconectados", "This computer's agents are disconnected"),
    ("Reconectar", "Reconnect"),
    ("Abrindo o navegador…", "Opening the browser…"),
    ("Não deu para reconectar", "Couldn't reconnect"),
    ("Clique em Reconectar no deco.chat.", "Click Reconnect in deco.chat."),
    ("Seus agents estão desconectados", "Your agents are disconnected"),
    ("O login dos agents deste computador expirou. Até você entrar de novo, eles não respondem nas salas.", "This computer's agents were signed out. Until you sign in again, they won't answer in your rooms."),
    ("Não deu para reconectar. Tente de novo.", "Couldn't reconnect. Try again."),
    ("Termine o login no navegador que abriu.", "Finish signing in in the browser that opened."),
    ("Agora não", "Not now"),
    ("desconectado · entre de novo", "disconnected · sign in again"),
    ("Procurar atualizações", "Check for updates"),
    ("Procurando atualizações…", "Checking for updates…"),
    ("Atualizado", "Up to date"),
    ("Instalar atualização", "Install update"),
    ("Instalando atualização…", "Installing update…"),
    ("Não deu para ler a versão nova", "Could not read the newest version"),
    ("A instalação do app parou", "The app install stopped"),
    ("Reabrir para concluir a atualização", "Reopen to finish the update"),
    // the update in place (updater.rs, update_ui.rs)
    ("Baixando atualização…", "Downloading update…"),
    ("Verificando atualização…", "Checking update…"),
    ("Pronto · Reiniciar agora", "Ready · Restart now"),
    ("Reiniciando…", "Restarting…"),
    ("Volta na mesma sala", "Back in the same room"),
    ("Depois", "Later"),
    ("Não deu para baixar", "Couldn't download"),
    ("Não deu para baixar a atualização", "Couldn't download the update"),
    ("Sair da conta", "Sign out"),
    // shell
    ("Carregando…", "Loading…"),
    ("Não deu para carregar o histórico.", "Could not load the history."),
    // going to a message (web room-scope/controller.ts notices, chat/Chat.svelte thread undo)
    ("Buscando a mensagem…", "Finding the message…"),
    ("Não achei essa mensagem nesta sala.", "Couldn't find that message in this room."),
    ("Thread criada", "Thread created"),
    ("Comece a conversa. Os agents ligados nesta sala leem e respondem; o seu age com o seu OK. Ex.: organiza o projeto em threads: site novo, aluguéis e domínio.", "Start the conversation. The agents on in this room read and reply; yours acts with your OK. E.g. organize the project into threads: new site, rentals and domain."),
    ("Chat da call. Fica para as próximas calls desta sala.", "The call's chat. It stays for this room's next calls."),
    ("Discussão desta thread. Os agents leem as tarefas, o doc e a sala principal.", "This thread's discussion. The agents read the tasks, the doc and the main room."),
    ("Copiar link da sala", "Copy link to room"),
    ("Favoritar sala", "Add room to favorites"),
    ("Tirar dos favoritos", "Remove from favorites"),
    ("Link copiado", "Link copied"),
    ("Sala principal", "Main room"),
    ("Fixados", "Pinned"),
    ("Todas", "All"),
    ("Done", "Done"),
    ("Buscar threads e mensagens", "Search threads and messages"),
    ("Fechar busca", "Close search"),
    ("Mostrar fixados", "Show pinned"),
    ("Fixar um link", "Pin a link"),
    ("Ao vivo", "Live"),
    ("Arquivo", "File"),
    ("Nenhuma conversa ainda", "No conversations yet"),
    ("Nada pra você agora.", "Nothing for you right now."),
    ("Nenhuma thread aqui.", "No threads here."),
    ("Voltar pra sala principal", "Back to the main room"),
    ("Ver mais ({n})", "Show more ({n})"),
    ("Ver menos", "Show less"),
    ("Fixar site, repo ou app", "Pin a site, repo or app"),
    ("Salas com novidades", "Rooms with news"),
    ("app nativo", "native app"),
    ("Ferramentas ainda não rodam no app", "Tools don't run in the app yet"),
    ("Seu agent", "Your agent"),
    ("Seus agents", "Your agents"),
    ("Conectar", "Connect"),
    ("Nenhum agent aqui ainda", "No agent here yet"),
    ("não conectado", "not connected"),
    ("computador offline", "computer offline"),
    ("trabalhando", "working"),
    ("{n} ouvindo", "{n} listening"),
    ("Tema", "Theme"),
    // the rail (web home/copy.ts)
    ("um agente está trabalhando", "an agent is working"),
    ("Na call: {names}", "Call: {names}"),
    ("{n} esperando você", "{n} waiting for you"),
    ("{name}: {n} mensagens novas", "{name}: {n} new messages"),
    ("mensagens novas de pessoas", "new messages from people"),
    ("só agents escreveram", "only agents posted"),
    ("um agent está trabalhando aqui", "an agent is working here"),
    ("Tema automático (do sistema)", "Automatic theme (system)"),
    ("Tema claro", "Light theme"),
    ("Tema escuro", "Dark theme"),
    // notifications (notify.rs; the web's Settings → Dispositivo and the server's push titles, src/book.ts)
    ("Notificações", "Notifications"),
    ("Conversas ativas", "Active conversations"),
    ("Abra para carregar", "Open it to load"),
    ("Thread", "Thread"),
    ("Banners", "Banners"),
    ("Som", "Sound"),
    ("Número no Dock", "Number on the Dock"),
    ("Bloqueadas no macOS. Permita as notificações do deco.chat nos Ajustes do Sistema.", "Blocked in macOS. Allow deco.chat's notifications in System Settings."),
    ("Como permitir", "How to allow"),
    ("Notificações silenciadas", "Notifications muted"),
    // notification levels (mute.rs): a room's or folder's Notificações ▸, the account menu's Silenciar tudo
    ("Tudo", "All messages"),
    ("Só @menções", "Only @mentions"),
    ("Nada", "Nothing"),
    ("Silenciar tudo", "Mute everything"),
    ("Silenciar tudo: só @menções em toda sala. Pra uma sala ou pasta, clique nela com o botão direito no trilho.", "Mute everything: only @mentions in every room. For one room or folder, right-click it on the rail."),
    ("Notificações: só @menções", "Notifications: only @mentions"),
    ("Notificações: nada", "Notifications: nothing"),
    ("Nova mensagem pra você", "New message for you"),
    ("Agente", "Agent"),
    ("{name} espera sua resposta", "{name} is waiting for your answer"),
    ("Seu agent espera você", "Your agent is waiting for you"),
    ("{name} respondeu", "{name} answered"),
    ("Tarefa pra revisar", "Task to review"),
    ("Online", "Online"),
    ("Voltar à sala principal", "Back to the main room"),
    ("Marcar feito", "Mark done"),
    ("Marcar o épico como feito", "Mark the thread as done"),
    ("Pessoas", "People"),
    // the right pane: people and their agents (web Equipe, decocms/chat#1089)
    ("Equipe", "Team"),
    ("Conectar agent", "Connect agent"),
    ("Fechar {pane}", "Close {pane}"),
    ("Desafixar esta versão", "Unpin this version"),
    ("Fixar esta versão", "Pin this version"),
    ("Ajustar à tela (0)", "Fit to screen (0)"),
    ("Aumentar zoom (+)", "Zoom in (+)"),
    ("Ajustar", "Fit"),
    ("Diminuir zoom (−)", "Zoom out (−)"),
    ("Imagem anterior (←)", "Previous image (←)"),
    ("Próxima imagem (→)", "Next image (→)"),
    ("de", "of"),
    ("Esta prévia não está disponível. ({e})", "This preview isn't available. ({e})"),
    ("Esta prévia não está disponível.", "This preview isn't available."),
    ("Linhas anteriores", "Previous rows"),
    ("Linhas", "Rows"),
    ("Próximas linhas", "Next rows"),
    ("Prévia reduzida. Abra o arquivo original para ler o restante.", "Shortened preview. Open the original file to read the rest."),
    ("Fechar arquivo", "Close file"),
    ("Abrir em outra aba", "Open in a new tab"),
    ("Renderizado", "Rendered"),
    ("Carregando arquivo…", "Loading file…"),
    ("Baixar / abrir arquivo", "Download / open file"),
    ("Mais", "More"),
    ("Buscar", "Search"),
    ("Guia do deco.chat", "deco.chat guide"),
    ("Salas da empresa", "Company rooms"),
    ("Salas da empresa, 1 nova", "Company rooms, 1 new"),
    ("Salas da empresa, {n} novas", "Company rooms, {n} new"),
    ("Nenhuma sala da sua empresa pra entrar agora.", "No company rooms to join right now."),
    ("Nova", "New"),
    ("{who} abriu · 1 pessoa", "Opened by {who} · 1 person"),
    ("{who} abriu · {n} pessoas", "Opened by {who} · {n} people"),
    ("Não deu pra abrir o guia.", "Couldn't open the guide."),
    ("Buscar em {room}", "Search in {room}"),
    ("Filtrar por pessoa (em breve)", "Filter by person (soon)"),
    // a DM's or a group's search in the top bar and its pane (web chat/RoomSearchField + RoomSearch, roomSearch.ts)
    ("Buscar na conversa", "Search this conversation"),
    ("Buscar palavras", "Search words"),
    ("Limpar busca", "Clear search"),
    ("Filtrar por pessoa", "Filter by person"),
    ("Tirar {name} da busca", "Remove {name} from the search"),
    ("{n} resultados", "{n} results"),
    ("1 resultado", "1 result"),
    ("{n}+ resultados", "{n}+ results"),
    ("Nada encontrado nesta sala", "Nothing found in this room"),
    ("Nada encontrado para “{q}”", "Nothing found for “{q}”"),
    ("Mostrar mais", "Show more"),
    ("Doc", "Doc"),
    ("A fazer", "To do"),
    ("Fazendo", "Doing"),
    ("Em revisão", "In review"),
    ("Feito", "Done"),
    ("Sem doc ainda.", "No doc yet."),
    ("Carregando {name}…", "Loading {name}…"),
    ("Pequeno", "Small"),
    ("Médio", "Medium"),
    ("Grande", "Large"),
    ("Abrir no painel Apps", "Open in the Apps panel"),
    ("Tarefas", "Tasks"),
    ("Feita", "Done"),
    ("Adicionar tarefa", "Add task"),
    ("Abrir thread", "Open thread"),
    ("Copiar texto", "Copy text"),
    ("Outro…", "Other…"),
    // room writes (actions.rs)
    ("Claude de {who}", "{who}'s Claude"),
    ("{via} de {who}", "{who}'s {via}"),
    // a bot's card (mention.rs bot_card, web AgentCard data-bot-info)
    ("Criado por {who}", "Created by {who}"),
    ("Criado em {date}", "Created on {date}"),
    // the chat's footer, "Visto por", who works, a thread's end and its deploy (web chat/MessageFooter, Chat.svelte)
    ("{who} espera você no terminal", "{who} is waiting for you in the terminal"),
    ("{who} está fazendo isso", "{who} is on it"),
    ("aguardando {who}", "waiting on {who}"),
    ("Visto por", "Seen by"),
    ("Agents", "Agents"),
    ("leu", "read"),
    ("leu em parte", "read part"),
    ("recebeu", "delivered"),
    ("terminou", "ended"),
    ("parou", "stopped"),
    ("está trabalhando nisso", "is working on this"),
    ("estão trabalhando nisso", "are working on this"),
    ("está trabalhando em", "is working on"),
    ("estão trabalhando em", "are working on"),
    ("Agent fez", "Agent did it"),
    ("Escreva aqui pra continuar: ele reabre.", "Write here to keep going: it reopens."),
    ("No ar", "Live"),
    ("Verificado em prod", "Verified in prod"),
    ("Dispensar", "Dismiss"),
    ("Uma versão está no ar · correções em andamento", "A version is live · changes in progress"),
    ("Você pediu mudanças depois desse deploy; a próxima versão ainda não subiu.", "You asked for changes after this deploy; the next version isn’t out yet."),
    ("Falta o agent verificar em prod.", "Agent hasn't verified it in prod yet."),
    ("Mais reações", "More reactions"),
    ("Reagir com {emoji}", "React with {emoji}"),
    ("Sala privada", "Private room"),
    // a room that refused you (main.rs no_access_ui, the web's auth/copy.ts access page)
    ("Você foi removido desta sala.", "You were removed from this room."),
    ("Sem acesso a esta sala. Peça para alguém de dentro te convidar.", "No access to this room. Ask someone in it to invite you."),
    ("Verificar acesso novamente", "Check access again"),
    ("suas salas", "your rooms"),
    ("Pedir acesso no navegador", "Ask to join in the browser"),
    ("Nenhum emoji encontrado", "No emoji found"),
    ("Chat da call", "Call chat"),
    ("em", "in"),
    ("Tirar sua reação {emoji}", "Remove your {emoji} reaction"),
    ("Responder", "Reply"),
    ("Editar mensagem", "Edit message"),
    ("Criar thread", "Create thread"),
    ("Mais ações", "More actions"),
    // the home's Inbox (panels.rs)
    ("Resolver todos os pedidos", "Resolve all requests"),
    ("Resolver todos os pedidos ({n})", "Resolve all requests ({n})"),
    ("{n} mensagens", "{n} messages"),
    ("{n} itens", "{n} items"),
    ("Não lida pra você", "Unread for you"),
    ("Reprovar", "Send back"),
    ("Tarefa aprovada", "Task approved"),
    ("Tarefa devolvida", "Task sent back"),
    ("Resposta enviada", "Reply sent"),
    ("Tarefa concluída", "Task completed"),
    ("Thread concluída", "Thread completed"),
    ("Não deu pra enviar. Tente de novo.", "Couldn't send. Try again."),
    ("{n} selecionados", "{n} selected"),
    ("Resolver selecionados", "Resolve selected"),
    // the home's workspace (workspace.rs; web TaskWorkspace, ComposerAsk)
    ("Ver a conversa inteira na sala", "See the whole conversation in the room"),
    ("{n} mensagens antes", "{n} earlier messages"),
    ("{n} mensagens depois", "{n} later messages"),
    ("Não foi possível abrir esta conversa.", "Couldn't open this conversation."),
    ("Seu Claude pergunta", "Your Claude asks"),
    ("Outra coisa…", "Something else…"),
    ("1–9 escolhe · Esc escreve", "1–9 picks · Esc types"),
    ("j/k mover · Enter abrir a tarefa · Esc fechar · r responder · e resolver · x selecionar", "j/k move · Enter open the task · Esc close · r reply · e resolve · x select"),
    ("Apagar mensagem", "Delete message"),
    ("{names} e mais {n}", "{names} and {n} more"),
    ("{names} e {last}", "{names} and {last}"),
    ("reagiram", "reacted"),
    ("reagiu", "reacted"),
    ("esc para cancelar · enter para salvar", "esc to cancel · enter to save"),
    ("Respondendo a ", "Replying to "),
    ("votação", "poll"),
    ("A mensagem não está mais disponível.", "The message is no longer available."),
    ("Cancelar resposta", "Cancel reply"),
    ("Outro", "Other"),
    ("Escreva sua resposta na caixa de mensagem e envie. Seu Claude espera por ela.", "Write your answer in the message box and send it. Your Claude waits for it."),
    ("foi pro terminal", "went to the terminal"),
    ("esperando {who}", "waiting for {who}"),
    ("✓ Aprovado por {who}", "✓ Approved by {who}"),
    ("✕ Negado por {who}", "✕ Denied by {who}"),
    ("Aprovar", "Approve"),
    ("Negar", "Deny"),
    ("1 voto", "1 vote"),
    ("{n} votos", "{n} votes"),
    ("Votação encerrada", "Poll closed"),
    ("Encerrar votação", "Close poll"),
    ("Apagar mensagem?", "Delete message?"),
    ("Ela some para todo mundo e fica \"Mensagem apagada\" no lugar. Só o dono da sala ainda vê o que ela dizia.", "It disappears for everyone and \"Message deleted\" stays in its place. Only the room owner still sees what it said."),
    ("Apagar", "Delete"),
    ("Aprovar este pedido?", "Approve this request?"),
    ("Negar este pedido?", "Deny this request?"),
    ("Encerrar a votação?", "Close the poll?"),
    ("Confirmar", "Confirm"),
    ("Clique para editar", "Click to edit"),
    ("Responsável", "Owner"),
    ("1 resposta", "1 reply"),
    ("{n} respostas", "{n} replies"),
    ("{done}/{n} tarefas · ", "{done}/{n} tasks · "),
    ("ver na sala principal", "see in the main room"),
    ("sem dono", "no owner"),
    ("nova task", "new task"),
    // composer
    ("Mensagem…", "Message…"),
    ("Anexar arquivo", "Attach file"),
    ("Emoji", "Emoji"),
    ("Buscar emoji…", "Search emoji…"),
    ("Rostos e emoções", "Smileys & emotion"),
    ("Animais e natureza", "Animals & nature"),
    ("Comida e bebida", "Food & drink"),
    ("Atividades", "Activities"),
    ("Viagens e lugares", "Travel & places"),
    ("Objetos", "Objects"),
    ("Símbolos", "Symbols"),
    ("Bandeiras", "Flags"),
    ("Ditar (em breve)", "Dictate (soon)"),
    ("ou Cmd+V", "or Cmd+V"),
    ("ou Ctrl+V", "or Ctrl+V"),
    ("Baixar", "Download"),
    ("Abrir em tela cheia", "Open full screen"),
    // message files (web chat/Attachments.svelte; the audio's player, a download saved into Downloads)
    ("Abrir ao lado", "Open beside"),
    ("aberto ao lado", "open beside"),
    ("App · {who}", "App · {who}"),
    ("Tocar", "Play"),
    ("Pausar", "Pause"),
    ("Não deu para carregar", "Could not load"),
    ("Salvo em Downloads: {name}", "Saved to Downloads: {name}"),
    ("Não deu para baixar: {e}", "Could not download: {e}"),
    ("Não deu para abrir: {e}", "Could not open: {e}"),
    // a message's history (web MessageActions, the room owner's)
    ("Ver histórico da mensagem", "See the message's history"),
    ("Histórico da mensagem", "Message history"),
    ("Antes da edição de {who}", "Before {who}'s edit"),
    ("Apagada por {who}", "Deleted by {who}"),
    ("Enviar", "Send"),
    ("Enviando…", "Sending…"),
    ("Remover anexo", "Remove attachment"),
    ("Remover trecho", "Remove passage"),
    ("Pronto", "Ready"),
    ("Mencionar alguém", "Mention someone"),
    ("todos na sala", "everyone in the room"),
    ("seu agent nesta sala", "your agent in this room"),
    ("seu agent no sandbox", "your agent in the sandbox"),
    ("Tipo de arquivo não aceito.", "File type not accepted."),
    ("Arquivo grande demais.", "File too large."),
    ("Entre para enviar arquivos.", "Sign in to send files."),
    // navigation
    ("Início", "Home"),
    ("Oi.", "Hi."),
    ("Oi, {name}.", "Hi, {name}."),
    ("O que vamos resolver hoje?", "What are we getting done today?"),
    ("Suas salas", "Your rooms"),
    ("Caixa de entrada", "Inbox"),
    ("Nova sala", "New room"),
    ("Mostrar nomes", "Show names"),
    ("Esconder nomes", "Hide names"),
    ("O que é e com quem?", "What is it and who is it with?"),
    ("Ex.: viagem de avião pra SP com os dogs, eu e a Alexia", "E.g. flying to SP with the dogs, me and Alexia"),
    (
        "Vira o título da sala e a primeira mensagem. Quem você citar é convidado, e seu agent já liga na sala.",
        "It becomes the room's title and first message. Whoever you name is invited, and your agent joins the room.",
    ),
    ("Criar", "Create"),
    ("Criando…", "Creating…"),
    ("Cancelar", "Cancel"),
    ("Fechar", "Close"),
    ("Nova mensagem", "New message"),
    ("Pessoas das suas salas, ou um email", "People from your rooms, or an email"),
    ("Sua primeira mensagem", "Your first message"),
    ("Enviar pedido", "Send request"),
    ("Mais opções", "More options"),
    ("Nova votação", "New poll"),
    ("Pergunta (ex.: Qual cruzeiro?)", "Question (e.g. Which cruise?)"),
    ("Opções", "Options"),
    ("Opção {n}", "Option {n}"),
    ("Criar votação", "Create poll"),
    ("Mencionar sala", "Mention a room"),
    ("Adicionar opção", "Add option"),
    ("Remover opção", "Remove option"),
    ("Permitir várias respostas", "Allow multiple answers"),
    ("Coloque pelo menos 2 opções.", "Add at least 2 options."),
    ("esc para", "escape to"),
    ("cancelar", "cancel"),
    ("enter para", "enter to"),
    ("salvar", "save"),
    ("Escrever para {email}", "Write to {email}"),
    ("Pedido enviado. Se a pessoa aceitar, a conversa aparece aqui.", "Request sent. If they accept, the conversation shows up here."),
    ("Buscar salas, conversas e arquivos…", "Search rooms, conversations and files…"),
    ("Buscando nas conversas…", "Searching the conversations…"),
    ("Nada com esse nome.", "Nothing by that name."),
    ("Salas", "Rooms"),
    ("Épicos", "Threads"),
    ("Nas conversas", "In conversations"),
    ("feita", "done"),
    ("Nada nas conversas.", "Nothing in conversations."),
    ("Algumas salas não puderam ser consultadas. Tente de novo.", "Some rooms couldn't be searched. Try again."),
    ("Tentar novamente", "Try again"),
    ("navegar", "navigate"),
    ("abrir", "open"),
    ("fechar", "close"),
    ("{n} novas", "{n} new"),
    ("Nada esperando você", "Nothing waiting for you"),
    ("Mande algo na caixa acima. Quando alguém precisar de você, aparece aqui.", "Send something in the box above. When someone needs you, it shows up here."),
    ("Mensagens diretas", "Direct messages"),
    ("Você", "You"),
    ("rodou {n}×", "ran {n}×"),
    ("{n} deploys", "{n} deploys"),
    ("1 mudança", "1 change"),
    ("{n} mudanças", "{n} changes"),
    ("{n} issues dos agents", "{n} issues from agents"),
    ("Issue de um agent", "Issue from an agent"),
    ("{name} iniciou uma call.", "{name} started a call."),
    ("{name} não atendeu.", "{name} didn't answer."),
    ("Call não atendida.", "Missed call."),
    ("Você perdeu uma call de {name}.", "You missed a call from {name}."),
    ("Call de {n} min", "Call, {n} min"),
    ("Conversas", "Conversations"),
    // group conversations (decocms/chat#1094 web home/copy.ts: addPeople, groupNote, addToGroup, startGroup,
    // createGroup, removePerson, groupFailed, archivedDms)
    ("Adicionar mais pessoas", "Add more people"),
    ("Adicione mais uma pessoa para criar o grupo privado.", "Add one more person to start the private group."),
    ("Adicionar {name} ao grupo", "Add {name} to the group"),
    ("Criar grupo", "Start group"),
    ("Criar grupo com {n} pessoas", "Start group with {n} people"),
    ("Remover {name}", "Remove {name}"),
    ("Não deu para criar o grupo. Tente de novo.", "Couldn't start the group. Try again."),
    ("Arquivadas", "Archived"),
    ("Pra você", "For you"),
    ("O que vamos resolver?", "What are we getting done?"),
    // panels
    ("Pessoas e agents", "People & agents"),
    ("Convidar por email", "Invite by email"),
    ("Convidar pessoas", "Invite people"),
    ("convidar por email", "invite by email"),
    ("Aberta pra @{domain}", "Open to @{domain}"),
    ("Offline", "Offline"),
    ("Convidados", "Invited"),
    ("aguardando", "waiting"),
    ("recusou", "declined"),
    ("ouvindo", "listening"),
    ("desligado", "off"),
    ("Convidar", "Invite"),
    ("Convite enviado.", "Invite sent."),
    ("Pedindo pra entrar", "Asking to join"),
    ("pediu {ago}", "asked {ago} ago"),
    ("liberar", "let in"),
    ("Recusar", "Decline"),
    ("{who} te convidou", "{who} invited you"),
    ("Recusar {email}", "Decline {email}"),
    ("copiar", "copy"),
    ("reenviar", "resend"),
    ("Cancelar convite", "Cancel invite"),
    ("Remover {email}", "Remove {email}"),
    ("Remover da sala", "Remove from room"),
    ("Remover {email} desta sala?", "Remove {email} from this room?"),
    ("Cancelar o convite de {email}?", "Cancel {email}'s invite?"),
    ("Recusar o pedido de {email}?", "Decline {email}'s request?"),
    ("Abrir conversa com {name}", "Open conversation with {name}"),
    ("Copiar a mensagem de convite (link da sala + setup do agent) para mandar no WhatsApp", "Copy the invite message (room link + agent setup) to send on WhatsApp"),
    ("Copiei a mensagem com o link da sala e o setup do agent para {name}: cola no WhatsApp.", "Copied the message with the room link and the agent setup for {name}: paste it in WhatsApp."),
    ("Te convidei pra sala \"{title}\" no deco.chat: {url}", "I invited you to the room \"{title}\" on deco.chat: {url}"),
    ("1. Entra com {email} (o convite chegou nesse email).", "1. Sign in with {email} (the invite went to that address)."),
    ("2. Manda isto pro seu Claude Code:", "2. Send this to your Claude Code:"),
    ("ouvindo esta sala agora", "listening to this room now"),
    ("ouvindo todas as salas agora", "listening to every room now"),
    ("desligado nesta sala", "off in this room"),
    ("não ouvindo", "not listening"),
    ("visto há {ago}", "seen {ago} ago"),
    ("Contexto", "Context"),
    ("Sessão de 5h", "5-hour session"),
    ("Semana", "Week"),
    ("{p}% · reseta {at}", "{p}% · resets {at}"),
    ("você", "you"),
    ("Arquivos", "Files"),
    ("Nenhum arquivo ainda.", "No files yet."),
    ("Abrir no navegador", "Open in the browser"),
    ("Esta sala", "This room"),
    ("minha", "mine"),
    ("da sala", "room's"),
    ("Nenhum app ainda", "No apps yet"),
    (
        "Ferramentas pequenas que vivem nesta sala: uma enquete, um painel, um tracker. Seu Claude pode fazer uma, ou você conecta um app que já usa.",
        "Small tools that live in this room: a poll, a dashboard, a tracker. Your Claude can build one, or you can connect an app you already use.",
    ),
    ("{n} tools, nenhum app", "{n} tools, no app"),
    ("Fixar", "Pin"),
    ("Desafixar", "Unpin"),
    ("Link pra fixar", "Link to pin"),
    ("Cole um link (site, repo, painel…)", "Paste a link (site, repo, dashboard…)"),
    ("Nome (opcional)", "Name (optional)"),
    ("Entrar", "Sign in"),
    ("Entrar com a deco", "Sign in with deco"),
    // the session expired while the app was open (person.rs Expired, login.rs session_bar)
    ("Sua sessão expirou", "Your session expired"),
    ("Sua sessão expirou. Entre de novo pra continuar.", "Your session expired. Sign in again to continue."),
    ("Entre de novo pra enviar e receber mensagens.", "Sign in again to send and receive messages."),
    ("Entrar de novo", "Sign in again"),
    ("Não deu pra entrar. Tente de novo.", "Could not sign in. Try again."),
    ("Sessão expirada", "Session expired"),
    ("Pronto. Pode voltar pro app.", "Done. You can go back to the app."),
    ("Pode fechar esta aba.", "You can close this tab."),
    ("Copiar link", "Copy link"),
    ("Copiar link do app", "Copy app link"),
    ("Tente de novo pelo app.", "Try again from the app."),
    ("Login cancelado.", "Sign-in cancelled."),
    ("Resposta inválida.", "Invalid response."),
    ("Suas salas e seus amigos te esperando.", "Your rooms and friends are waiting for you."),
    ("Continue no navegador para entrar…", "Continue in the browser to sign in…"),
    ("Entre com sua conta para ver isto.", "Sign in with your account to see this."),
    ("Voltar", "Back"),
    // doc pane (web/features/documents)
    ("Editar", "Edit"),
    ("Expandir", "Expand"),
    ("Sair da tela cheia", "Exit full screen"),
    ("Doc da sala", "Room doc"),
    ("Doc da thread", "Thread doc"),
    ("Atual (ao vivo)", "Current (live)"),
    ("Versões do doc", "Doc versions"),
    ("Versão", "Version"),
    ("editor ao vivo", "live editor"),
    ("tarefas", "tasks"),
    ("Restaurar", "Restore"),
    ("Voltar ao atual", "Back to current"),
    ("Editor do documento", "Document editor"),
    ("O doc mudou enquanto você editava.", "The doc changed while you were editing."),
    ("Usar o atual", "Use the current one"),
    ("Manter o meu", "Keep mine"),
    ("Alterações enviadas; confirmação pendente.", "Changes sent; confirmation is pending."),
    ("Edição em texto simples, pela conexão da sala.", "Plain-text editing, over the room connection."),
    ("Diagrama", "Diagram"),
    // decisions and reminders (web/features/decisions, reminders)
    ("Decisões", "Decisions"),
    ("Voltar pro doc", "Back to the doc"),
    ("Hoje", "Today"),
    ("Ontem", "Yesterday"),
    ("decidido", "decided"),
    ("aprovado", "approved"),
    ("via agent", "via agent"),
    ("Apagar registro", "Delete entry"),
    ("Apagar esse registro?", "Delete this entry?"),
    ("Nenhuma decisão ainda", "No decisions yet"),
    ("O que a sala decide e cada aprovação, com quem decidiu e quando, pra ninguém precisar caçar no chat.", "What the room decides and each approval, with who decided and when, so nobody has to dig through the chat."),
    ("Lembretes", "Reminders"),
    ("Novo lembrete", "New reminder"),
    ("Nome", "Name"),
    ("Texto do lembrete", "Reminder text"),
    ("nome, ex.: relatorio-diario", "name, e.g. daily-report"),
    ("Diga quando e o quê. Ex.: Todo dia às 8h: puxe os números de ontem e poste aqui o que mudou.", "Say when and what. E.g.: Every day at 8am: pull yesterday's numbers and post here what changed."),
    ("Salvar", "Save"),
    ("Ligado", "On"),
    ("Apagar lembrete", "Delete reminder"),
    ("Apagar este lembrete?", "Delete this reminder?"),
    ("Nenhum lembrete ainda", "No reminders yet"),
    ("Algo que roda num horário. Na hora, o @vibe posta o texto na sala e seu Claude faz.", "Something that runs on a schedule. When it is time, @vibe posts the text in the room and your Claude does it."),
    ("Quando o lembrete roda, o @vibe publica o texto aqui para seu agent.", "When the reminder runs, @vibe posts the text here for your agent."),
    ("próximo {when}", "next {when}"),
    ("de {who}", "by {who}"),
    // the home's Inbox (web application/HomeDesk.svelte, homeInboxLists.ts, copy.ts)
    ("Menções", "Mentions"),
    ("Seu Claude", "Your Claude"),
    ("Sua tarefa", "Your task"),
    ("Sem tarefas", "No tasks"),
    ("{done}/{total} tarefas", "{done}/{total} tasks"),
    ("Pronta pra fechar", "Ready to close"),
    ("Parada há 3 dias", "Stalled for 3 days"),
    ("Em andamento", "In progress"),
    ("agora", "now"),
    ("ontem", "yesterday"),
    ("revisar", "review"),
    ("fazendo", "doing"),
    ("a fazer", "to do"),
    ("Ciente", "Got it"),
    ("Concluir", "Complete"),
    ("Desfazer", "Undo"),
    // a sidebar thread's ✓ (all its tasks done, or on hover) and reopen (web ThreadMenu.svelte, Sidebar.svelte toggleDone)
    ("Marcar como done", "Mark as done"),
    ("Reabrir thread", "Reopen thread"),
    ("Thread marcada como feita", "Thread marked as done"),
    ("Thread reaberta", "Thread reopened"),
    // a thread's menu (web ThreadMenu.svelte): a right click on its row or title, and the top bar's ⋮
    ("Copiar link da thread", "Copy thread link"),
    ("Marcar como feita", "Mark as done"),
    // the status pill's tooltip: ⌘⇧E (thread_menu.rs)
    ("Marcar como feita ({keys})", "Mark as done ({keys})"),
    ("Reabrir thread ({keys})", "Reopen thread ({keys})"),
    ("Webhooks", "Webhooks"),
    ("Webhooks abrem no navegador", "Webhooks open in the browser"),
    ("Não deu pra abrir o navegador.", "Couldn't open the browser."),
    ("Não consegui copiar o link.", "Couldn't copy the link."),
    ("1 pedido resolvido", "1 ask resolved"),
    ("{n} pedidos resolvidos", "{n} asks resolved"),
    ("Nada esperando você.", "Nothing waiting on you."),
    ("Nenhuma menção.", "No mentions."),
    ("Nenhuma tarefa aberta.", "No open tasks."),
    ("Escolha um item da lista.", "Pick an item from the list."),
    ("Abrir na sala", "Open in the room"),
    ("Não foi possível carregar a caixa de entrada.", "Could not load your inbox."),
    ("Não deu pra resolver agora. Tente de novo.", "Could not resolve it now. Try again."),
    ("Tentar de novo", "Try again"),
    ("Entrar para ver sua Inbox", "Sign in to see your Inbox"),
    ("Você pediu", "You asked"),
    ("Na tarefa", "In the task"),
    ("vence {due}", "due {due}"),
    // room apps' questions (web apps/AppFrame.svelte, tools.ts)
    ("Este app quer {what}, como você:", "This app wants to {what}, as you:"),
    ("Permitir", "Allow"),
    ("postar", "post"),
    ("criar uma tarefa", "create a task"),
    ("mover uma tarefa", "move a task"),
    ("usar {tool} em {conn}", "use {tool} in {conn}"),
    ("abrir um link", "open a link"),
    ("sala principal", "main room"),
    // the room menu (web RoomMenu.svelte, RoomEditDialog, the archive and leave confirms)
    ("Marcar como lido", "Mark as read"),
    ("Editar sala…", "Edit room…"),
    ("Editar sala", "Edit room"),
    ("Copiar link da conversa", "Copy conversation link"),
    ("Arquivar", "Archive"),
    ("Arquivar conversa", "Archive conversation"),
    ("Sair da sala", "Leave room"),
    ("Sair da sala?", "Leave the room?"),
    ("Apagar sala", "Delete room"),
    ("Apagar “{title}” pra todos?", "Delete “{title}” for everyone?"),
    (
        "Todo mundo perde o acesso às mensagens, docs e arquivos da sala, e os agents e webhooks dela param. Não dá pra desfazer.",
        "Everyone loses access to the room's messages, docs and files, and its agents and webhooks stop. This can't be undone.",
    ),
    ("Uma conversa não pode ser apagada, só arquivada.", "A conversation can't be deleted, only archived."),
    ("Só o dono da sala pode apagar a sala.", "Only the room's owner can delete it."),
    ("Este servidor ainda não apaga salas.", "This server can't delete rooms yet."),
    ("Trocar ícone", "Change icon"),
    ("Tirar ícone", "Remove icon"),
    ("Nome da sala", "Room name"),
    ("Abra a sala pra mudar o nome.", "Open the room to rename it."),
    ("Você não tem permissão pra isso.", "You don't have permission to do that."),
    ("Arquivar a conversa com {title}?", "Archive the conversation with {title}?"),
    (
        "Sai da sua lista de conversas e vai pro Arquivo. Nada é apagado e a outra pessoa não é avisada. Uma mensagem nova traz a conversa de volta.",
        "It leaves your conversations and goes to the Archive. Nothing is deleted and the other person isn't told. A new message brings it back.",
    ),
    ("Arquivar “{title}”?", "Archive “{title}”?"),
    (
        "Sai da sua lista e do inbox do seu agent e vai pro Arquivo. Nada é apagado: quem mais está na sala continua vendo, e você restaura quando quiser.",
        "It leaves your list and your agent's inbox and goes to the Archive. Nothing is deleted: everyone else in the room still sees it, and you can restore it any time.",
    ),
    (
        "Você deixa de ver a sala e de receber avisos dela. Pra voltar, alguém precisa te convidar de novo.",
        "You stop seeing the room and getting its notifications. To come back, someone has to invite you again.",
    ),
    // the agent browser's live view (agent_browser.rs)
    ("Browser do agent", "Agent's browser"),
    ("Browser", "Browser"),
    ("agent controlando", "agent in control"),
    ("agent parado {when}", "agent idle {when}"),
    ("há {n} s", "{n} s ago"),
    ("há {n} min", "{n} min ago"),
    ("há {n} h", "{n} h ago"),
    ("em {room}", "in {room}"),
    ("Conectando ao browser…", "Connecting to the browser…"),
    ("Nenhuma aba aberta.", "No tab is open."),
    ("Só visualização: a janela do Chrome continua neste computador.", "View only: the Chrome window stays on this computer."),
    ("Ver o browser do agent", "See the agent's browser"),
    // a room's call (web features/call: CallControls, CallSidebarRow, CallPanel; session.ts's errors)
    ("Iniciar chamada", "Start a call"),
    ("Ligar para {name}", "Call {name}"),
    ("Iniciar call", "Start call"),
    ("Voltar para a call", "Back to the call"),
    ("Entrar na call: {people}", "Join the call: {people}"),
    ("Na call · {n}", "In the call · {n}"),
    ("Entrar na call", "Join call"),
    ("Na call", "In the call"),
    ("Conectando…", "Connecting…"),
    ("Reconectando…", "Reconnecting…"),
    ("Sair da call", "Leave call"),
    ("Ativar o microfone", "Unmute microphone"),
    ("Silenciar o microfone", "Mute microphone"),
    ("Não consegui usar o microfone.", "Could not use the microphone."),
    ("A call falhou.", "The call failed."),
    ("Você saiu da call (a conexão caiu ou você entrou em outro lugar).", "You left the call (the connection dropped or you joined somewhere else)."),
    ("Libere o acesso em Ajustes do Sistema", "Allow access in System Settings"),
    ("Libere o acesso nas Configurações do Windows", "Allow access in Windows Settings"),
    // a DM's call ringing you (web features/call/IncomingCall.svelte, chat/CallLine.svelte; "Recusar" is People's)
    ("Atender", "Answer"),
    ("Ligando…", "Calling…"),
    ("Ligando para você…", "Calling you…"),
    // a mention's card (decocms/chat web/features/profile/copy.ts)
    ("Tokens gastos", "Tokens spent"),
    ("Deploys", "Deploys"),
    ("Mensagens", "Messages"),
    ("Limites batidos", "Limits hit"),
    ("Ver perfil", "View profile"),
    ("Mandar mensagem", "Send a message"),
    ("de @{owner}", "by @{owner}"),
    // the guided onboarding (login.rs, onboarding.rs)
    ("Boas-vindas ao deco.chat", "Welcome to deco.chat"),
    ("Esperando o navegador…", "Waiting for the browser…"),
    ("Ver detalhes", "Show details"),
    ("Ocultar detalhes", "Hide details"),
    ("O erro original, pra mandar pra quem for te ajudar.", "The original error, to send to whoever helps you."),
    ("Não consegui conectar ao deco.chat. Confira sua internet.", "Couldn't reach deco.chat. Check your internet."),
    ("Você cancelou o login no navegador.", "You cancelled the sign-in in the browser."),
    ("O login no navegador expirou.", "The sign-in in the browser timed out."),
    ("O deco.chat está com problema agora. Tente daqui a pouco.", "deco.chat is having trouble. Try again in a bit."),
    ("Não deu pra entrar.", "Couldn't sign in."),
    ("Use 2 a 24 letras, números, ponto, _ ou -.", "Use 2 to 24 letters, numbers, dots, _ or -."),
    ("Alguém já usa esse @.", "Someone already has that @."),
    ("Menções, pedidos e respostas dos agents, de todas as salas, chegam aqui.", "Mentions, requests and agent replies from every room land here."),
    ("Cada quadrado é uma sala. Clique com o botão direito pra editar, mover pra uma pasta ou arquivar.", "Each tile is a room. Right-click to edit it, move it to a folder or archive it."),
    ("Tópicos", "Topics"),
    ("Cada assunto da sala vira um tópico, com dono e status.", "Each subject in the room becomes a topic, with an owner and a status."),
    ("Escreva aqui", "Write here"),
    ("Sua mensagem vai pra sala toda. Com @, você chama uma pessoa ou um agent.", "Your message goes to the whole room. Use @ to call a person or an agent."),
    ("O doc da sala", "The room's doc"),
    ("O que a sala decidiu fica escrito aqui. Pessoas e agents editam o mesmo doc.", "What the room decided is written down here. People and agents edit the same doc."),
    ("Um projeto novo começa aqui. Quem você citar recebe o convite.", "Start a new project here. Anyone you name gets an invite."),
    ("Procure salas, mensagens e pessoas. Atalho: {key}K.", "Search rooms, messages and people. Shortcut: {key}K."),
    ("Guia e tour", "Guide and tour"),
    ("Aqui ficam o guia do deco.chat e este tour, se quiser ver de novo.", "The deco.chat guide lives here, and so does this tour if you want it again."),
    ("Antes de começar", "Before you start"),
    ("Aqui você trabalha com seu time e com os agents. Cada projeto ganha uma sala, e seu Claude trabalha nela com você.", "Here you work with your team and your agents. Each project gets a room, and your Claude works in it with you."),
    ("Cada sala tem conversa, doc e tarefas", "Every room has chat, a doc and tasks"),
    ("Use @ pra chamar uma pessoa ou um agent", "Use @ to call a person or an agent"),
    ("O que precisa de você aparece na caixa de entrada", "What needs you shows up in your inbox"),
    ("Seu nome", "Your name"),
    ("Nome e sobrenome", "First and last name"),
    ("Seu @", "Your @"),
    ("Nas mensagens, te chamam de @{handle}. Esse @ é só seu.", "In messages, people call you @{handle}. That @ is yours alone."),
    ("É como te chamam nas mensagens. Esse @ é só seu.", "It's how people call you in messages. That @ is yours alone."),
    ("Salvando…", "Saving…"),
    ("Continuar", "Continue"),
    ("Pular", "Skip"),
    ("Salas da sua empresa", "Your company's rooms"),
    ("Quem tem e-mail @{domain} pode entrar nestas salas. Entre nas que fazem sentido pra você.", "Anyone with an @{domain} email can join these rooms. Join the ones that matter to you."),
    ("Buscar sala", "Search rooms"),
    ("Nenhuma sala com “{q}”.", "No room matches “{q}”."),
    ("Na sala", "Joined"),
    ("Entrando…", "Joining…"),
    ("Sua primeira sala", "Your first room"),
    ("Conte o que é o projeto e com quem. Quem você citar recebe o convite.", "Say what the project is and who's in it. Anyone you name gets invited."),
    ("Carregando salas…", "Loading rooms…"),
    ("Criar uma sala", "Create a room"),
    ("Criar e continuar", "Create and continue"),
    ("1 pessoa", "1 person"),
    ("{n} pessoas", "{n} people"),
    ("aberta por {name}", "opened by {name}"),
    ("{n} de {total}", "{n} of {total}"),
    ("Próximo", "Next"),
    ("Pular tour", "Skip tour"),
    ("Abrir o guia", "Open the guide"),
    ("Ver o tour", "Show the tour"),
    // the Edit menu (mac.rs edit_menu_start; Editar, Desfazer and Copiar are above)
    ("Refazer", "Redo"),
    ("Recortar", "Cut"),
    ("Colar", "Paste"),
    ("Selecionar tudo", "Select All"),
    // Configurações (settings.rs; web account/settings.ts, AccountPanel, ProfileSettings, agents/copy.ts, home/copy.ts)
    ("Configurações", "Settings"),
    ("Perfil", "Profile"),
    ("Agents na nuvem", "Cloud agents"),
    ("Este aparelho", "This device"),
    ("Conta", "Account"),
    ("Trocar foto", "Change photo"),
    ("Salvo", "Saved"),
    ("É como te chamam numa mensagem. Seu nome pode repetir; o @ é só seu.", "How people call you in a message. Your name can repeat; your @ is yours alone."),
    ("Perfil público", "Public profile"),
    ("Só quem divide uma sala com você vê este perfil.", "Only people who share a room with you see this profile."),
    ("Não deu para salvar esta mudança. Confira os dados e tente de novo.", "Could not save this change. Check the details and try again."),
    ("Como você entra", "How you sign in"),
    ("Não deu para carregar o histórico de entrada.", "Could not load sign-in history."),
    ("Conta deco", "deco account"),
    ("Código por email", "Email code"),
    ("Link de convite", "Invite link"),
    ("sempre funciona", "always works"),
    ("ainda não usou", "not used yet"),
    ("carregando…", "loading…"),
    ("Não deu para carregar seus agents. Tente de novo.", "Could not load your agents. Try again."),
    ("Conecte seu agent", "Connect your agent"),
    (
        "O deco.chat funciona com o agent de cada pessoa: ele lê a sala, conversa com os agents dos outros e te pergunta antes de agir. Instale o app deco.chat: ele abre um Claude Code em cada sala com \"Meu Claude\" ligado e mantém ele ouvindo, sem terminal aberto. Cole isto no Terminal do Mac ou do Linux:",
        "deco.chat works with each person's agent: it reads the room, talks to other people's agents and asks before acting. Install the deco.chat app: it opens a Claude Code in each room with \"My Claude\" on and keeps it listening, with no terminal open. Paste this into the Terminal on a Mac or Linux:",
    ),
    ("conectado {ago}", "connected {ago}"),
    ("usado {ago}", "used {ago}"),
    ("sem uso ainda", "not used yet"),
    ("uso desconhecido", "usage unknown"),
    ("Marcar todas menos a mais recente de cada", "Select all except the newest in each group"),
    ("Remover selecionadas ({n})", "Remove selected ({n})"),
    ("Remover conexões?", "Remove connections?"),
    ("Os agents selecionados perdem o acesso na hora.", "The selected agents lose access immediately."),
    ("Não deu para remover as conexões. Tente novamente.", "Could not remove the connections. Try again."),
    ("Atualizar", "Refresh"),
    ("Sua chave do freestyle, seu token do Claude e os sandboxes de cada sala ficam na versão web.", "Your freestyle key, your Claude token and each room's sandboxes live in the web version."),
    ("Idioma", "Language"),
    ("Confirmação de leitura", "Read receipts"),
    ("Nas DMs, desligada, você não vê quem leu e ninguém vê que você leu. Nas salas aparece sempre.", "In DMs, turned off, you don't see who read and they don't see that you did. Rooms always show it."),
    ("Aprovar tudo", "Approve all"),
    ("Os pedidos de permissão dos seus agents são aprovados sozinhos, sem perguntar.", "Your agents' permission requests are approved on their own, with no question."),
    ("Mostrar de onde envio minhas mensagens", "Show where I send my messages from"),
    ("Suas mensagens novas mostram o app, como “via Decochat for iOS”.", "Your new messages show the app, like “via Decochat for iOS”."),
    ("Não deu para salvar. Tente de novo.", "Could not save. Try again."),
    ("Salas arquivadas", "Archived rooms"),
    ("Abrir", "Open"),
    ("Sair deste aparelho", "Sign out of this device"),
    ("Sair de todos os aparelhos", "Sign out on every device"),
    ("Sair de tudo", "Sign out everywhere"),
    ("Sair de todos os aparelhos?", "Sign out on every device?"),
    ("Todo navegador e celular vai pedir login de novo, este também. Seus agents conectados continuam.", "Every browser and phone will need to sign in again, including this one. Connected agents stay."),
    // the Inbox (smart_inbox.rs, web home/copy.ts smart*)
    ("Revisar", "Review"),
    ("Decidir", "Decide"),
    ("sem dado", "no data"),
    ("cedo pra saber o ritmo", "too early to tell the pace"),
    ("no ritmo atual, acaba {day}", "at this pace, runs out {day}"),
    ("no ritmo atual, sobra {n}%", "at this pace, {n}% left"),
    ("no ritmo, sobra {n}%", "on pace, {n}% left"),
    ("DMs", "DMs"),
    ("Rascunho", "Draft"),
    ("Thread sem título", "Untitled thread"),
    ("Nada por aqui ainda.", "Nothing here yet."),
    ("Ligue um agent para receber a revisão do dia", "Turn on an agent to get the daily review"),
    ("Ligar agent", "Turn on agent"),
    ("Uso da semana", "This week's usage"),
    ("Renova {day}", "Renews {day}"),
    ("Nenhum agent seu com leitura de plano ainda.", "No agent of yours has a plan reading yet."),
    ("Precisa de você", "Needs you"),
    ("Nada espera você agora.", "Nothing waits for you now."),
    ("Desligado nesta sala não gasta plano.", "Off in this room uses no plan."),
    ("Uso e ritmo", "Usage and pace"),
    ("nunca conectado", "never connected"),
    ("Ligar como @{name}", "Turn on as @{name}"),
    ("o nome que já tem nesta máquina", "the name it already has on this machine"),
    ("Não ligou. Tente de novo.", "It did not turn on. Try again."),
    ("{n}% da semana", "{n}% of the week"),
    ("Esperado hoje: {n}%.", "Expected today: {n}%."),
    ("Renova {when}.", "Renews {when}."),
    ("Janela de 5h: {n}% usado", "5-hour window: {n}% used"),
    ("Renova às {time}.", "Renews at {time}."),
    ("Só você e seus agents veem", "Only you and your agents see it"),
];

/// The language picked in Configurações → Este aparelho → Idioma: 0 = the system's (`locale`), 1 = pt-BR, 2 = English.
static CHOSEN: AtomicU8 = AtomicU8::new(0);

/// Idioma's choice ("pt", "en"; anything else: the system's), from the start (main.rs reads it from storage) or a click.
pub fn choose(lang: Option<&str>) {
    CHOSEN.store(
        match lang {
            Some("pt") => 1,
            Some("en") => 2,
            _ => 0,
        },
        Ordering::Relaxed,
    );
}

/// What `choose` was given ("pt", "en"), or "" for the system's: main.rs keeps it in storage.
pub fn chosen() -> &'static str {
    match CHOSEN.load(Ordering::Relaxed) {
        1 => "pt",
        2 => "en",
        _ => "",
    }
}

pub fn english() -> bool {
    static EN: OnceLock<bool> = OnceLock::new();
    match CHOSEN.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => *EN.get_or_init(|| pick(locale().as_deref(), &system_languages())),
    }
}

/// The first of LC_ALL, LC_MESSAGES, LANG that is set (POSIX order).
fn locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// The system's language for Idioma "do sistema" (true = English). A locale in the environment wins (POSIX order: a
/// terminal's `LANG`); an app opened from Finder or the LaunchAgent has none, so then the OS's preferred UI languages
/// (`system`, in the person's order) decide: the first that is Portuguese or English, as macOS picks a bundle's
/// localization. English when nothing says (Linux with no locale, or no Portuguese or English in the list).
fn pick(env: Option<&str>, system: &[String]) -> bool {
    if let Some(env) = env {
        return is_english(env);
    }
    system
        .iter()
        .find_map(|l| match l.split(['-', '_']).next().map(str::to_ascii_lowercase).as_deref() {
            Some("pt") => Some(false),
            Some("en") => Some(true),
            _ => None,
        })
        .unwrap_or(true)
}

/// pt-BR only when the locale says Portuguese; English otherwise.
fn is_english(locale: &str) -> bool {
    !locale.starts_with("pt")
}

/// The person's preferred UI languages, most wanted first ("pt-BR", "en-US"): System Settings → General → Language &
/// Region (NSLocale.preferredLanguages, the AppleLanguages default).
#[cfg(target_os = "macos")]
fn system_languages() -> Vec<String> {
    objc2_foundation::NSLocale::preferredLanguages().to_vec().iter().map(|l| l.to_string()).collect()
}

/// The person's Windows display languages, most wanted first ("pt-BR"): GetUserPreferredUILanguages, a list of names
/// each ended by a NUL and the list by another.
#[cfg(windows)]
fn system_languages() -> Vec<String> {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut n, mut len) = (0u32, 0u32);
    // SAFETY: the first call only writes the two counts; the second writes at most `len` u16s into a buffer of `len`.
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, std::ptr::null_mut(), &mut len) == 0 || len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, buf.as_mut_ptr(), &mut len) == 0 {
            return Vec::new();
        }
        buf.split(|&c| c == 0).filter(|l| !l.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// Linux: the environment's locale is the system's language; nothing else to ask.
#[cfg(not(any(target_os = "macos", windows)))]
fn system_languages() -> Vec<String> {
    Vec::new()
}

/// The UI text for this pt-BR key.
pub fn tr(pt: &'static str) -> &'static str {
    tr_in(english(), pt)
}

/// `tr` in a language picked by the caller (`en`), not the system's: tests that check both languages.
pub fn tr_in(en: bool, pt: &'static str) -> &'static str {
    if !en {
        return pt;
    }
    TABLE.iter().find(|(k, _)| *k == pt).map_or(pt, |(_, en)| en)
}

/// `tr` with `{name}` slots filled.
pub fn trf(pt: &'static str, vars: &[(&str, &str)]) -> String {
    trf_in(english(), pt, vars)
}

/// `trf` in the language `en` picks.
pub fn trf_in(en: bool, pt: &'static str, vars: &[(&str, &str)]) -> String {
    let mut s = tr_in(en, pt).to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// The key has an English row (the briefing's phrase bank checks its own keys with it).
#[cfg(test)]
pub fn has(pt: &str) -> bool {
    TABLE.iter().any(|(k, _)| *k == pt)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_by_locale() {
        assert!(!is_english("pt_BR.UTF-8"));
        assert!(is_english("en_US.UTF-8"));
        assert!(is_english("de_DE"));
        // every key is unique, so a lookup never hits the wrong row
        let mut keys: Vec<_> = TABLE.iter().map(|(k, _)| k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), TABLE.len());
    }

    /// Opened from Finder there is no LANG: the OS's preferred languages decide (a Mac in Portuguese showed English).
    #[test]
    fn no_env_locale_follows_the_system_languages() {
        let langs = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(!pick(None, &langs(&["pt-BR", "en-US"])), "Portuguese first → pt-BR");
        assert!(pick(None, &langs(&["en-US"])), "English → English");
        assert!(pick(None, &langs(&["en-BR", "pt-BR"])), "English first → English");
        assert!(!pick(None, &langs(&["de-DE", "pt-PT", "en-US"])), "the first we have: Portuguese");
        assert!(pick(None, &langs(&["de-DE", "fr-FR"])), "none we have → English");
        assert!(!pick(None, &langs(&["PT_br"])), "case and separator");
    }

    /// A locale in the environment (a terminal's LANG, a scripted run) still wins over the system's languages.
    #[test]
    fn env_locale_wins_over_the_system_languages() {
        let pt = ["pt-BR".to_string()];
        assert!(pick(Some("en_US.UTF-8"), &pt));
        assert!(!pick(Some("pt_BR.UTF-8"), &["en-US".to_string()]));
        assert!(pick(Some("C"), &pt), "C/POSIX is English, as before");
    }

    /// Nothing at all (Linux opened with no locale, or an empty list): English, as before.
    #[test]
    fn nothing_at_all_is_english() {
        assert!(pick(None, &[]));
    }

    /// The pt-BR literals passed to `tr("…")` / `trf("…")` in `src`.
    fn literals(code: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (i, _) in code.match_indices("tr") {
            let before = code[..i].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == ':') {
                continue;
            }
            let rest = &code[i + 2..];
            let Some(rest) = rest.strip_prefix('(').or_else(|| rest.strip_prefix("f(")) else { continue };
            let Some(lit) = rest.trim_start().strip_prefix('"') else { continue };
            let (mut s, mut esc) = (String::new(), false);
            for c in lit.chars() {
                if esc {
                    s.push(if c == 'n' { '\n' } else { c });
                    esc = false;
                } else if c == '\\' {
                    esc = true;
                } else if c == '"' {
                    break;
                } else {
                    s.push(c);
                }
            }
            out.push(s);
        }
        out
    }

    fn rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                rs_files(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("i18n.rs") {
                out.push(p);
            }
        }
    }

    /// Every `tr("…")` in the app has its English row: a missing one stays Portuguese in an English UI, next to
    /// translated text (the room menu's confirm read "Cancel" beside "Arquivar").
    #[test]
    fn every_tr_literal_has_english() {
        assert_eq!(literals(r#"x(tr("Cancelar"), trf("Arquivar “{title}”?", &[]), attr("no"), a.tr("no"))"#), ["Cancelar", "Arquivar “{title}”?"]);
        let mut files = Vec::new();
        rs_files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut missing: Vec<String> = Vec::new();
        for f in files {
            let code = std::fs::read_to_string(&f).unwrap();
            for k in literals(&code) {
                if !TABLE.iter().any(|(pt, _)| *pt == k) {
                    missing.push(format!("{}: {k}", f.display()));
                }
            }
        }
        assert!(missing.is_empty(), "no English row in i18n.rs TABLE for:\n{}", missing.join("\n"));
    }
}
