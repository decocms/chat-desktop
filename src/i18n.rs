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
    ("Reagir (em breve)", "React (soon)"),
    ("Mais reações (em breve)", "More reactions (soon)"),
    ("Responder (em breve)", "Reply (soon)"),
    ("Abrir thread", "Open thread"),
    ("Criar thread (em breve)", "Create thread (soon)"),
    ("Copiar texto", "Copy text"),
    ("Outro…", "Other…"),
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
    ("Entre com sua conta para ver isto.", "Sign in with your account to see this."),
    ("Voltar", "Back"),
];

pub fn english() -> bool {
    static EN: OnceLock<bool> = OnceLock::new();
    *EN.get_or_init(|| is_english(&locale()))
}

/// The first of LC_ALL, LC_MESSAGES, LANG that is set (POSIX order).
fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default()
}

/// pt-BR when the locale is Portuguese (or unset: Gui's default), English otherwise.
fn is_english(locale: &str) -> bool {
    !(locale.is_empty() || locale.starts_with("pt") || locale == "C" || locale == "POSIX")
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
        assert!(!is_english(""));
        assert!(is_english("en_US.UTF-8"));
        assert!(is_english("de_DE"));
        // every key is unique, so a lookup never hits the wrong row
        let mut keys: Vec<_> = TABLE.iter().map(|(k, _)| k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), TABLE.len());
    }
}
