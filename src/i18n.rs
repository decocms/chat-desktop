//! UI text in one table, pt-BR or English by the system locale (`LC_ALL`, `LC_MESSAGES`, `LANG`), like the web's
//! `t("Fechar")`: the Portuguese text is the key, `tr` gives it back or its English. Words from the web's copy
//! (web/features/home/copy.ts, composer, people, files).

use std::sync::OnceLock;

/// (pt-BR, English)
const TABLE: &[(&str, &str)] = &[
    // shell
    ("Carregando…", "Loading…"),
    ("Copiar link da sala", "Copy link to room"),
    ("Link copiado", "Link copied"),
    ("Sala principal", "Main room"),
    ("Fixados", "Pinned"),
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
    ("Online", "Online"),
    ("Voltar à sala principal", "Back to the main room"),
    ("Marcar feito", "Mark done"),
    ("Marcar o épico como feito", "Mark the thread as done"),
    ("Pessoas", "People"),
    ("Mais", "More"),
    ("Buscar", "Search"),
    ("Buscar em {room}", "Search in {room}"),
    ("Filtrar por pessoa (em breve)", "Filter by person (soon)"),
    ("Doc", "Doc"),
    ("A fazer", "To do"),
    ("Fazendo", "Doing"),
    ("Requer ação", "Needs action"),
    ("Feito", "Done"),
    ("Sem doc ainda.", "No doc yet."),
    ("Carregando {name}…", "Loading {name}…"),
    ("Nada por aqui nas últimas 40 mensagens.", "Nothing here in the last 40 messages."),
    ("Tarefas", "Tasks"),
    ("Feita", "Done"),
    ("Adicionar tarefa", "Add task"),
    ("Abrir thread", "Open thread"),
    ("Copiar texto", "Copy text"),
    ("Outro…", "Other…"),
    // room writes (actions.rs)
    ("Claude de {who}", "{who}'s Claude"),
    ("{via} de {who}", "{who}'s {via}"),
    ("Mais reações", "More reactions"),
    ("Reagir com {emoji}", "React with {emoji}"),
    ("Responder", "Reply"),
    ("Editar mensagem", "Edit message"),
    ("Criar thread", "Create thread"),
    ("Mais ações", "More actions"),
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
    ("Anexar arquivo", "Attach a file"),
    ("Emoji", "Emoji"),
    ("Buscar emoji…", "Search emoji…"),
    ("Ditar (em breve)", "Dictate (soon)"),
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
    ("Escrever para {email}", "Write to {email}"),
    ("Pedido enviado. Se a pessoa aceitar, a conversa aparece aqui.", "Request sent. If they accept, the conversation shows up here."),
    ("Buscar salas, conversas e arquivos…", "Search rooms, conversations and files…"),
    ("Buscando nas conversas…", "Searching the conversations…"),
    ("Nada com esse nome.", "Nothing by that name."),
    ("Salas", "Rooms"),
    ("Épicos", "Threads"),
    ("Nas conversas", "In conversations"),
    ("navegar", "navigate"),
    ("abrir", "open"),
    ("fechar", "close"),
    ("{n} novas", "{n} new"),
    ("Nada esperando você", "Nothing waiting for you"),
    ("Mande algo na caixa acima. Quando alguém precisar de você, aparece aqui.", "Send something in the box above. When someone needs you, it shows up here."),
    ("Mensagens diretas", "Direct messages"),
    ("Você", "You"),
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
    ("Pronto. Pode voltar pro app.", "Done. You can go back to the app."),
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
}
