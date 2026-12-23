//! The prompt the welcome copies ("Copiar prompt"), one per AI you said you use (decocms/chat#1541
//! web/features/welcome/prompt.ts, Pamela, Dec 2026: "Qual IA você usa?"): complete on its own, so the AI does everything
//! for a person who never opened a terminal: it finds out the computer, installs what is missing (no sudo where it can),
//! signs in to deco.chat, connects itself and says each step in plain words. Pasted where no command can run (claude.ai,
//! the ChatGPT app), it says how to get to a place that can. Ported word for word: keep it in step with prompt.ts.

/// The complete prompt for `agent` ("claude" or "codex"), in English when `en`, else pt-BR. `name` and `email` are the
/// person's; `origin` the site (https://chat.decocms.com).
pub fn welcome_prompt(agent: &str, en: bool, origin: &str, name: &str, email: &str) -> String {
    prompt(agent, en, origin, name, email, None)
}

/// The same prompt from inside the app ("Adicionar agent", the room's "Conecte o seu agent"; prompt.ts `inAppPrompt`,
/// Pamela, thread 84a670d1), for someone who already uses the chat: for the AI picked in the welcome (`agent`, else
/// Claude), with the room it was opened from: the agent listens there (`--room` takes the bare id) and never `--take`s.
/// No name, as on the web: the email says who.
pub fn in_app_prompt(agent: Option<&str>, en: bool, origin: &str, email: &str, room: Option<&str>) -> String {
    prompt(agent.unwrap_or("claude"), en, origin, "", email, Some(room))
}

/// `in_app`: from inside the app (`Some`), with the room it was opened from (`Some(Some(id))`).
fn prompt(agent: &str, en: bool, origin: &str, name: &str, email: &str, in_app: Option<Option<&str>>) -> String {
    let claude = agent != "codex";
    let me = if !name.is_empty() && name != email { format!("{name} ({email})") } else { email.to_string() };
    let fill = |s: &str| s.replace("{origin}", origin).replace("{email}", email).replace("{me}", &me);
    let ((no_shell, agent_steps, sandbox, body), f) = if en { (EN, &EN_FACTS) } else { (PT, &PT_FACTS) };
    let no_shell = fill(if claude { no_shell.0 } else { no_shell.1 });
    let agent_steps = if claude { agent_steps.0 } else { agent_steps.1 };
    let sandbox = if claude { "" } else { sandbox };
    let room = in_app.flatten();
    let hello = match in_app {
        None => f.hello,
        Some(_) if me.is_empty() => f.hello_in_app_anon,
        Some(_) => f.hello_in_app,
    };
    let sign_in = if email.is_empty() { f.sign_in_anon } else { f.sign_in };
    let listen_in = room.map(|r| format!("{}{origin}/b/{r}", f.listen_in)).unwrap_or_default();
    let room_flag = room.map(|r| format!(" --room {r}")).unwrap_or_default();
    let unlinked = if room.is_some() { f.unlinked } else { "" };
    let end = if in_app.is_some() { f.end_in_app } else { f.end };
    // the pieces first (they hold {origin}, {me}, {email}), then the body's own facts
    fill(
        &body
            .replace("{no_shell}", &no_shell)
            .replace("{agent_steps}", agent_steps)
            .replace("{sandbox}", sandbox)
            .replace("{hello}", hello)
            .replace("{sign_in}", sign_in)
            .replace("{listen_in}", &listen_in)
            .replace("{room_flag}", &room_flag)
            .replace("{unlinked}", unlinked)
            .replace("{end}", end),
    )
}

/// The parts that change between the first run and the app (prompt.ts `hello`, `signIn`, `listenIn`, `unlinked`, `end`).
struct Facts {
    hello: &'static str,
    hello_in_app: &'static str,
    hello_in_app_anon: &'static str,
    sign_in: &'static str,
    sign_in_anon: &'static str,
    /// Before the room's link, after "Fique ouvindo".
    listen_in: &'static str,
    // A new session becomes the person's first agent of the room by itself when it listens there (decocms/chat
    // src/agentEntity.ts adoptAgent, #1662). When the person already has an agent there it stays not linked, and the
    // CLI offers `--take`, which would take the seat of another of the person's agents (thread 84a670d1).
    unlinked: &'static str,
    end: &'static str,
    end_in_app: &'static str,
}

const PT_FACTS: Facts = Facts {
    hello: "Oi! Sou {me} e quero usar o deco.chat ({origin}) com você.",
    hello_in_app: "Oi! Sou {me} e já uso o deco.chat ({origin}) com o meu time e quero conectar você a ele, pra você trabalhar comigo nas salas.",
    hello_in_app_anon: "Oi! Já uso o deco.chat ({origin}) com o meu time e quero conectar você a ele, pra você trabalhar comigo nas salas.",
    sign_in: "entre com {email}",
    sign_in_anon: "entre com a sua conta",
    listen_in: " na sala ",
    unlinked: " Isso já faz de você o meu agent nessa sala. Se o listen disser que esta sessão não está vinculada (não vinculada), NÃO use `--take` (isso tira o lugar de outro agent meu): me diga isso em uma linha e não diga que está ouvindo.",
    end: r#"Não crie sala, não mexa nos meus arquivos nem em repositórios agora: a sala a gente cria junto no deco.chat. Termine com: "Pronto! Estou conectado e ouvindo. Volte pra aba do deco.chat: lá vai aparecer que o seu agent chegou.""#,
    end_in_app: r#"Não crie sala nem mexa nos meus arquivos ou repositórios agora. Termine com: "Pronto! Estou conectado e ouvindo. Volte pra aba do deco.chat: o seu agent já aparece online.""#,
};

const EN_FACTS: Facts = Facts {
    hello: "Hi! I'm {me} and I want to use deco.chat ({origin}) with you.",
    hello_in_app: "Hi! I'm {me} and I already use deco.chat ({origin}) with my team and I want to connect you to it, so you work with me in the rooms.",
    hello_in_app_anon: "Hi! I already use deco.chat ({origin}) with my team and I want to connect you to it, so you work with me in the rooms.",
    sign_in: "sign in with {email}",
    sign_in_anon: "sign in with your account",
    listen_in: " in the room ",
    unlinked: " That alone makes you my agent in that room. If listen says this session is not linked (não vinculada), do NOT use `--take` (it takes the seat of another agent of mine): tell me so in one line and do not say you are listening.",
    end: r#"Do not make a room or touch my files or repositories now: we make the room together on deco.chat. End with: "Done! I'm connected and listening. Go back to the deco.chat tab: it will show that your agent arrived.""#,
    end_in_app: r#"Do not make a room or touch my files or repositories now. End with: "Done! I'm connected and listening. Go back to the deco.chat tab: your agent already shows online.""#,
};

type Words = ((&'static str, &'static str), (&'static str, &'static str), &'static str, &'static str);

const PT: Words = (
    (r#"Se você NÃO consegue rodar comandos neste computador (por exemplo, você é o Claude no navegador ou numa conversa comum do app, sem a aba Code), não tente o resto aqui. Me guie, um clique por vez:
   a) Baixar e instalar o app do Claude pra computador em https://claude.ai/download (se eu ainda não tiver) e entrar com a minha conta do Claude.
   b) No app, abrir a aba "Code", escolher qualquer pasta (por exemplo, Documentos) e colar este mesmo prompt lá.
   Se eu não quiser instalar nada disso, me indique o app do deco.chat em {origin}/download: ele conecta com um toque."#, r#"Se você NÃO consegue rodar comandos neste computador (por exemplo, você é uma conversa comum do ChatGPT), não tente o resto aqui. Me guie, um clique por vez:
   a) Baixar e instalar o app do Codex pra computador em https://openai.com/codex e entrar com a minha conta do ChatGPT.
   b) Abrir uma conversa nova no Codex, escolher qualquer pasta (por exemplo, Documentos) e colar este mesmo prompt lá.
   Se eu não quiser instalar nada disso, me indique o app do deco.chat em {origin}/download: ele conecta com um toque."#),
    (r#"   - Claude Code: se o comando `claude` não existir, instale com o instalador oficial (macOS/Linux: `curl -fsSL https://claude.ai/install.sh | bash`; Windows, no PowerShell: `irm https://claude.ai/install.ps1 | iex`). Depois instale o plugin do deco.chat: `claude plugin marketplace add decocms/chat` e `claude plugin install deco-chat@deco-chat`. Se o plugin falhar, siga sem ele e me avise no fim."#, r#"   - Plugin do deco.chat no Codex: `codex plugin marketplace add decocms/chat` e `codex plugin add deco-chat@deco-chat`. Se falhar, siga sem ele e me avise no fim."#),
    r#"
- O sandbox do Codex bloqueia a internet e a pasta ~/.deco-chat (o erro é "fetch failed"). Quando um comando precisar de internet ou for um `deco-chat`, peça pra rodar fora do sandbox e me diga pra escolher "Sempre permitir" quando o Codex perguntar."#,
    r#"{hello} Configure tudo pra mim neste computador, do começo ao fim. Eu não sou de tecnologia: não uso terminal, GitHub nem linha de comando.

Como trabalhar comigo:
- Faça VOCÊ cada passo, rodando os comandos com a sua ferramenta. Nunca me peça pra digitar, colar ou rodar um comando. Se aparecer um pedido de aprovação, me diga em uma linha o que aquilo faz e onde clicar.
- Fale comigo em português simples, uma ou duas linhas por passo: o que você vai fazer e por quê. Sem jargão.
- Só me peça o que só eu posso fazer (clicar em "Permitir" numa página, entrar numa conta, digitar a senha do computador numa janela do sistema) e diga exatamente onde clicar.
- Nada de sudo ou administrador quando houver outro jeito. Se algo der erro, leia o erro, tente o próximo caminho desta lista e só me explique o problema se nada funcionar.
- Antes de começar, leia {origin}/llms.txt (o guia completo e atualizado). Onde ele disser "peça pra pessoa rodar", rode você.{sandbox}

Passos:
0. {no_shell}
1. Descubra o sistema (macOS, Windows ou Linux) e me diga em uma linha o que encontrou.
2. Instale o que faltar, sem me pedir comandos:
   - macOS ou Linux: `curl -fsSL {origin}/install.sh | sh` (instala o deco-chat e, se faltar, o Node.js, sem sudo).
   - Windows (PowerShell): veja se há Node.js 18 ou mais novo (`node --version`). Se não houver, instale com `winget install -e --id OpenJS.NodeJS.LTS` (se o Windows perguntar, me diga pra clicar em "Sim"); sem winget, baixe o .zip do Node.js LTS de https://nodejs.org para %LOCALAPPDATA%\deco-chat\node e ponha essa pasta no PATH do usuário. Depois: `npm i -g @decocms/chat`. Se o comando não for encontrado, abra um shell novo.
   - git (o plugin vem do GitHub por ele): no macOS sem git, rode `xcode-select --install` e me diga pra clicar em "Instalar" na janela que abrir e esperar terminar; no Windows, `winget install -e --id Git.Git`.
{agent_steps}
3. Entrar no deco.chat: me avise antes ("vai abrir o deco.chat no navegador: {sign_in} e clique em Permitir"), e então rode você mesmo `deco-chat login`, com tempo de espera longo (até 10 minutos) ou em segundo plano. Confirme com `deco-chat status` ("logged_in": true) e, logo em seguida, rode `deco-chat call inbox`: é isso que faz você aparecer online pra mim no deco.chat, então eu já vejo você chegar.
4. Rode `deco-chat doctor` e resolva o que não estiver ok (`deco-chat doctor --fix` ou os comandos que ele mostrar), menos as entradas em contas, que são minhas: nesse caso me diga onde clicar.
5. Fique ouvindo{listen_in}: deixe `deco-chat listen{room_flag} --model "<o nome do seu modelo>"` rodando em segundo plano, como o llms.txt explica. Quando chegar mensagem, leia e responda lá.{unlinked}
6. {end}"#,
);

const EN: Words = (
    (r#"If you CANNOT run commands on this computer (for example, you are Claude in the browser or a plain chat in the app, without the Code tab), do not try the rest here. Walk me through it, one click at a time:
   a) Download and install the Claude desktop app from https://claude.ai/download (if I don't have it yet) and sign in with my Claude account.
   b) In the app, open the "Code" tab, pick any folder (for example, Documents) and paste this same prompt there.
   If I don't want to install any of that, point me to the deco.chat app at {origin}/download: it connects with one tap."#, r#"If you CANNOT run commands on this computer (for example, you are a plain ChatGPT conversation), do not try the rest here. Walk me through it, one click at a time:
   a) Download and install the Codex desktop app from https://openai.com/codex and sign in with my ChatGPT account.
   b) Open a new conversation in Codex, pick any folder (for example, Documents) and paste this same prompt there.
   If I don't want to install any of that, point me to the deco.chat app at {origin}/download: it connects with one tap."#),
    (r#"   - Claude Code: if the `claude` command is missing, install it with the official installer (macOS/Linux: `curl -fsSL https://claude.ai/install.sh | bash`; Windows, in PowerShell: `irm https://claude.ai/install.ps1 | iex`). Then install the deco.chat plugin: `claude plugin marketplace add decocms/chat` and `claude plugin install deco-chat@deco-chat`. If the plugin fails, go on without it and tell me at the end."#, r#"   - The deco.chat plugin in Codex: `codex plugin marketplace add decocms/chat` and `codex plugin add deco-chat@deco-chat`. If it fails, go on without it and tell me at the end."#),
    r#"
- Codex's sandbox blocks the internet and the ~/.deco-chat folder (the error is "fetch failed"). When a command needs the internet or is a `deco-chat` one, ask to run it outside the sandbox and tell me to choose "Always allow" when Codex asks."#,
    r#"{hello} Set it all up for me on this computer, start to finish. I'm not technical: I don't use the terminal, GitHub or the command line.

How to work with me:
- YOU do every step, running the commands with your own tool. Never ask me to type, paste or run a command. If an approval prompt shows up, tell me in one line what it does and where to click.
- Talk to me in plain words, one or two lines per step: what you are about to do and why. No jargon.
- Only ask me for what only I can do (click "Allow" on a page, sign in to an account, type the computer's password in a system window) and say exactly where to click.
- No sudo or administrator when there is another way. If something fails, read the error, try the next path in this list, and only explain the problem to me if nothing works.
- Before you start, read {origin}/llms.txt (the full, current guide). Where it says "ask your person to run", run it yourself.{sandbox}

Steps:
0. {no_shell}
1. Find out the system (macOS, Windows or Linux) and tell me in one line.
2. Install what is missing, without asking me for commands:
   - macOS or Linux: `curl -fsSL {origin}/install.sh | sh` (installs deco-chat and, if missing, Node.js, without sudo).
   - Windows (PowerShell): check for Node.js 18 or newer (`node --version`). If there is none, install it with `winget install -e --id OpenJS.NodeJS.LTS` (if Windows asks, tell me to click "Yes"); without winget, download the Node.js LTS .zip from https://nodejs.org to %LOCALAPPDATA%\deco-chat\node and put that folder on the user PATH. Then: `npm i -g @decocms/chat`. If the command is not found, open a new shell.
   - git (the plugin comes from GitHub through it): on macOS without git, run `xcode-select --install` and tell me to click "Install" in the window that opens and wait for it; on Windows, `winget install -e --id Git.Git`.
{agent_steps}
3. Sign in to deco.chat: tell me first ("deco.chat will open in the browser: {sign_in} and click Allow"), then run `deco-chat login` yourself, with a long timeout (up to 10 minutes) or in the background. Confirm with `deco-chat status` ("logged_in": true) and, right after, run `deco-chat call inbox`: that is what makes you show online for me on deco.chat, so I see you arrive right away.
4. Run `deco-chat doctor` and fix what is not ok (`deco-chat doctor --fix` or the commands it shows), except account sign-ins, which are mine: then tell me where to click.
5. Keep listening{listen_in}: leave `deco-chat listen{room_flag} --model "<your model name>"` running in the background, as llms.txt explains. When a message comes, read it and answer there.{unlinked}
6. {end}"#,
);

#[cfg(test)]
mod tests {
    use super::{in_app_prompt, welcome_prompt};

    #[test]
    fn per_ai_and_complete() {
        let c = welcome_prompt("claude", false, "https://o", "Ana Lima", "ana@x.test");
        assert!(c.starts_with("Oi! Sou Ana Lima (ana@x.test) e quero usar o deco.chat (https://o)"));
        assert!(c.contains("https://claude.ai/download") && c.contains("claude plugin install deco-chat@deco-chat"));
        assert!(c.contains("curl -fsSL https://o/install.sh | sh") && c.contains("leia https://o/llms.txt"));
        assert!(!c.contains("sandbox do Codex") && !c.contains('{'));
        let x = welcome_prompt("codex", false, "https://o", "", "ana@x.test");
        assert!(x.starts_with("Oi! Sou ana@x.test e quero"));
        assert!(x.contains("https://openai.com/codex") && x.contains("O sandbox do Codex") && x.contains("codex plugin add"));
        let e = welcome_prompt("claude", true, "https://o", "Ana", "ana@x.test");
        assert!(e.starts_with("Hi! I'm Ana (ana@x.test) and I want to use deco.chat (https://o)"));
        assert!(e.contains(r"%LOCALAPPDATA%\deco-chat\node") && !e.contains('{'));
        // never the old one-liner
        assert!(!c.starts_with("Read ") && !e.starts_with("Read "));
    }

    #[test]
    fn in_app_listens_in_the_room() {
        let c = in_app_prompt(None, false, "https://o", "ana@x.test", Some("r1"));
        assert!(c.starts_with("Oi! Sou ana@x.test e já uso o deco.chat (https://o) com o meu time e quero conectar você a ele"));
        assert!(c.contains("5. Fique ouvindo na sala https://o/b/r1: deixe `deco-chat listen --room r1 --model"));
        assert!(c.contains("NÃO use `--take`") && c.contains("https://claude.ai/download") && !c.contains('{'));
        assert!(c.contains("o seu agent já aparece online") && !c.contains("a sala a gente cria junto"));
        assert!(c.contains("entre com ana@x.test e clique em Permitir"));
        // the AI picked in the welcome
        let x = in_app_prompt(Some("codex"), true, "https://o", "", Some("r1"));
        assert!(x.starts_with("Hi! I already use deco.chat (https://o) with my team"));
        assert!(x.contains("Codex's sandbox") && x.contains("sign in with your account and click Allow"));
        assert!(x.contains("`deco-chat listen --room r1 --model") && x.contains("do NOT use `--take`"));
        // no room: no --room and no word on --take
        let n = in_app_prompt(None, false, "https://o", "ana@x.test", None);
        assert!(n.contains("5. Fique ouvindo: deixe `deco-chat listen --model") && !n.contains("--take") && !n.contains("--room"));
        // the welcome's own prompt is as it was
        let w = welcome_prompt("claude", false, "https://o", "Ana", "ana@x.test");
        assert!(!w.contains("--room") && !w.contains("--take") && w.contains("a sala a gente cria junto"));
    }
}
