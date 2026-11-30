//! UI text in one table, pt-BR or English by the system locale (`LC_ALL`, `LC_MESSAGES`, `LANG`), like the web's
//! `t("Fechar")`: the Portuguese text is the key, `tr` gives it back or its English. Words from the web's copy
//! (web/features/home/copy.ts, composer, people, files).

use std::sync::OnceLock;

/// (pt-BR, English)
const TABLE: &[(&str, &str)] = &[
    // shell
    ("Carregando…", "Loading…"),
    ("Sala principal", "Main room"),
    ("Fixados", "Pinned"),
    ("Fixar site, repo ou app", "Pin a site, repo or app"),
    ("Salas com novidades", "Rooms with news"),
    ("app nativo", "native app"),
    ("Ferramentas ainda não rodam no app", "Tools don't run in the app yet"),
    ("Seu agent", "Your agent"),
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
