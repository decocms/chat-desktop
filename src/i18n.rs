//! UI text in one table, pt-BR or English by the system locale (`LC_ALL`, `LC_MESSAGES`, `LANG`), like the web's
//! `t("Fechar")`: the Portuguese text is the key, `tr` gives it back or its English. Words from the web's copy
//! (web/features/home/copy.ts, composer, people, files).

use std::sync::OnceLock;

/// (pt-BR, English)
const TABLE: &[(&str, &str)] = &[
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
    ("A mensagem pode ter no máximo 4000 caracteres.", "A message can have at most 4000 characters."),
    ("Anexe no máximo 10 arquivos por mensagem.", "Attach at most 10 files per message."),
    ("Espere os anexos terminarem ou remova-os.", "Wait for the attachments to finish or remove them."),
    ("A mensagem não está mais disponível. Cancele a resposta para continuar.", "The message is no longer available. Cancel the reply to continue."),
    ("A sala recusou esta mensagem. Seu rascunho foi mantido.", "The room refused this message. Your draft was kept."),
    ("A mensagem está vazia.", "The message is empty."),
    ("O tópico não está mais disponível. Seu rascunho foi mantido.", "The thread is no longer available. Your draft was kept."),
    ("Não enviei: parece {reason}. Segredo não entra na sala, nem pra você nem pros agents. Manda por um canal seguro.", "Not sent: it looks like {reason}. Secrets don't go in the room, not for you nor for the agents. Send it through a safe channel."),
    ("só imagens (png, jpg, webp, gif), PDF, HTML, Markdown, .txt, .csv e áudio.", "only images (png, jpg, webp, gif), PDF, HTML, Markdown, .txt, .csv and audio."),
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
    ("Procurar atualizações", "Check for updates"),
    ("Procurando atualizações…", "Checking for updates…"),
    ("Atualizado", "Up to date"),
    ("Instalar atualização", "Install update"),
    ("Instalando atualização…", "Installing update…"),
    ("Não deu para ler a versão nova", "Could not read the newest version"),
    ("A instalação do app parou", "The app install stopped"),
    ("Reabrir para concluir a atualização", "Reopen to finish the update"),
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
    ("mensagens novas de pessoas", "new messages from people"),
    ("só agents escreveram", "only agents posted"),
    ("um agent está trabalhando aqui", "an agent is working here"),
    ("Tema automático (do sistema)", "Automatic theme (system)"),
    ("Tema claro", "Light theme"),
    ("Tema escuro", "Dark theme"),
    // notifications (notify.rs; the web's Settings → Dispositivo and the server's push titles, src/book.ts)
    ("Notificações", "Notifications"),
    ("Banners", "Banners"),
    ("Som", "Sound"),
    ("Número no Dock", "Number on the Dock"),
    ("Pra silenciar uma sala, clique nela com o botão direito no trilho.", "To mute a room, right-click it on the rail."),
    ("Silenciar notificações", "Mute notifications"),
    ("Ativar notificações", "Unmute notifications"),
    ("Notificações silenciadas", "Notifications muted"),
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
    ("Doc", "Doc"),
    ("A fazer", "To do"),
    ("Fazendo", "Doing"),
    ("Requer ação", "Needs action"),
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
    ("Uma versão está no ar · correções em andamento", "A version is live · changes in progress"),
    ("Você pediu mudanças depois desse deploy; a próxima versão ainda não subiu.", "You asked for changes after this deploy; the next version isn’t out yet."),
    ("Falta o agent verificar em prod.", "Agent hasn't verified it in prod yet."),
    ("Mais reações", "More reactions"),
    ("Reagir com {emoji}", "React with {emoji}"),
    ("Sala privada", "Private room"),
    // a room that refused you (main.rs no_access_ui, the web's auth/copy.ts access page)
    ("Você não está nesta sala", "You're not in this room"),
    ("Ela é fechada, ou o link está errado. Peça acesso no navegador: quem está nela libera.", "It's closed, or the link is wrong. Ask to join in the browser: someone in it lets you in."),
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
    ("Ditar (em breve)", "Dictate (soon)"),
    ("ou Cmd+V", "or Cmd+V"),
    ("ou Ctrl+V", "or Ctrl+V"),
    ("Baixar", "Download"),
    ("Abrir em tela cheia", "Open full screen"),
    // a message's history (web MessageActions, the room owner's)
    ("Ver histórico da mensagem", "See the message's history"),
    ("Histórico da mensagem", "Message history"),
    ("Antes da edição de {who}", "Before {who}'s edit"),
    ("Apagada por {who}", "Deleted by {who}"),
    ("Enviar", "Send"),
    ("Enviando…", "Sending…"),
    ("Remover anexo", "Remove attachment"),
    ("Pronto", "Ready"),
    ("Mencionar alguém", "Mention someone"),
    ("todos na sala", "everyone in the room"),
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
    ("Nada fixado ainda.", "Nothing pinned yet."),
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
];

pub fn english() -> bool {
    static EN: OnceLock<bool> = OnceLock::new();
    *EN.get_or_init(|| is_english(&locale()))
}

/// The first of LC_ALL, LC_MESSAGES, LANG that is set (POSIX order).
fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default()
}

/// pt-BR only when the locale says Portuguese; English otherwise, also unset (an app opened from Finder has no LANG).
fn is_english(locale: &str) -> bool {
    !locale.starts_with("pt")
}

/// The UI text for this pt-BR key.
pub fn tr(pt: &'static str) -> &'static str {
    if !english() {
        return pt;
    }
    TABLE.iter().find(|(k, _)| *k == pt).map_or(pt, |(_, en)| en)
}

/// `tr` with `{name}` slots filled.
pub fn trf(pt: &'static str, vars: &[(&str, &str)]) -> String {
    let mut s = tr(pt).to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_by_locale() {
        assert!(!is_english("pt_BR.UTF-8"));
        assert!(is_english(""));
        assert!(is_english("en_US.UTF-8"));
        assert!(is_english("de_DE"));
        // every key is unique, so a lookup never hits the wrong row
        let mut keys: Vec<_> = TABLE.iter().map(|(k, _)| k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), TABLE.len());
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
