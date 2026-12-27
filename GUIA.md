# Guia rápido do RSCode Agent

O RSCode Agent é um fork do [RSCode](https://github.com/rokartur/rscode) (o VS Code 1.151.0 refeito em Rust) que abre numa central de agentes: seus projetos em pastas e subpastas, com Claude Code, Codex e terminais dentro de cada um, e o editor completo a um atalho de distância.

## Usar

- **Abrir pasta…** (embaixo, à esquerda) põe um projeto na barra. O ícone ao lado cria uma pasta. Arraste projetos e pastas para dentro de outras, em quantos níveis quiser: isso só organiza a barra, nada muda no disco.
- **Todos os agentes** é um fluxograma ao vivo: do centro saem os projetos e, de cada um, os agentes com o que fazem agora. Azul trabalha, verde terminou e laranja espera você, com **Permitir** e **Negar** ao lado. Clique em qualquer ponto para abrir. Se preferir sem movimento, ligue **Reduzir movimento** no sistema.
- Clicar num projeto abre o agente dele. O botão direito tem **Ao Clicar, Abrir** (Claude Code, Codex, Terminal ou Onde parei), renomear, mover e trocar a cor.
- Claude Code e Codex precisam estar instalados e com login feito no seu computador. O RSCode Agent roda os programas de verdade, no terminal, com a sua conta.
- Um terminal que você abre sempre (o banco, um servidor) pode ficar salvo: **+ → Salvar Terminal…**, com um nome e o comando. Ele aparece no **+** do projeto ou de todos. O comando fica gravado em texto, então não ponha senhas nele. Quando o app reabre, o comando volta digitado e só roda quando você aperta Enter.
- No Mac, o ícone do celular no alto à direita abre o **simulador do iPhone** ao lado do agente ou do código. Dá para tocar, arrastar e digitar nele com o mouse e o teclado. Precisa do Xcode com um simulador de iPhone baixado, de um Mac com Apple Silicon e do Node.js 20 ou mais novo; na primeira vez ele baixa o [serve-sim](https://github.com/EvanBacon/serve-sim) e pode levar alguns minutos. O Claude abre o painel sozinho quando você pede para rodar ou conferir um app de iPhone. Fechar o painel para a transmissão e deixa o simulador ligado.
- Você também pode pedir ao Claude: "crie a pasta Clientes/Loja e ponha nela a API e o Front". Ele já vem ligado ao editor. Organizar é direto. Iniciar, ler, escrever ou parar outro agente, abrir terminal e tirar projeto pedem a sua confirmação.

## Atalhos

| Ação | Mac | Linux e Windows |
|---|---|---|
| Alternar entre agente e código | ⌃⌘E | Ctrl+Alt+E |
| Ir para um projeto | ⌃⌘P | Ctrl+Alt+P |
| Próximo agente que espera você | ⌃⌘A | Ctrl+Alt+A |
| Todos os agentes | ⌃⌘B | Ctrl+Alt+B |
| Terminal avulso | ⌃⌘T | Ctrl+Alt+T |
| Novo Claude Code, novo Codex | ⌃⌘N, ⌃⌘X | Ctrl+Alt+N, Ctrl+Alt+X |
| Terminais salvos | ⌃⌘K | Ctrl+Alt+K |
| Novo terminal do projeto | ⌘T | Ctrl+Shift+T |
| Chat ou terminal | ⌃⌘J | Ctrl+Alt+J |
| Simulador do iPhone | ⌃⌘U | |
| Dividir | ⌃⌘S | Ctrl+Alt+S |
| Trocar de aba, encerrar a aba | ⌃Tab, ⌘W | Ctrl+Tab, Ctrl+Shift+W |

No modo Código valem todos os atalhos do VS Code.

## Gerar o app para Mac

Pelo GitHub, sem instalar nada: no repositório, **Actions → macOS App → Run workflow**. O app sai em **Artifacts**. Ele não tem assinatura da Apple, então na primeira vez o Mac bloqueia: libere em **Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim**. Em repositório privado, os minutos de Mac do GitHub são cobrados do seu plano.

No próprio Mac: siga a seção Build do [README.md](README.md) e depois rode `port/tools/macos/package-app`.

## Trocar o nome

O nome, os identificadores e o endereço de atualização ficam em `port/product.json`, e o ícone em `port/AppIcon.icon`, `port/AppIcon.png` e `port/AppIcon.ico`. Hoje o RSCode Agent não se atualiza sozinho: as versões do RSCode substituiriam a sua.

Como funciona por dentro: [docs/agent-hub.md](docs/agent-hub.md).
