<p align="center">
  <img src="assets/icon-128.png" width="84" height="84" alt="" />
</p>

<h1 align="center">Packpilot 0.1</h1>

<p align="center">
  Monte modpacks de Minecraft Java, encontre mods compatíveis e descubra por que o jogo fechou.<br />
  Use o catálogo diretamente ou conecte sua IA para pedir mudanças pelo chat.
</p>

<p align="center">
  <a href="#baixar"><strong>Baixar o Packpilot</strong></a> ·
  <a href="#primeiros-passos">Primeiros passos</a> ·
  <a href="#funcionalidades">Funcionalidades</a> ·
  <a href="#ias-suportadas">IAs suportadas</a> ·
  <a href="#como-compilar">Como compilar</a>
</p>

<p align="center">
  <img src="assets/screenshots/chat.png" alt="Tela inicial do Packpilot com o chat, os atalhos e os mods populares" width="100%" />
</p>

## Baixar

| Sistema | Download | Como abrir |
| --- | --- | --- |
| Windows x64 | [Executável](https://github.com/kirwsy/packpilot/releases/download/v0.1.0/Packpilot-v0.1.0-windows-x64.exe) · [ZIP](https://github.com/kirwsy/packpilot/releases/download/v0.1.0/Packpilot-v0.1.0-windows-x64.zip) | Abra o `.exe` diretamente. |
| macOS Intel e Apple Silicon | [DMG](https://github.com/kirwsy/packpilot/releases/download/v0.1.0/Packpilot-v0.1.0-macos-universal.dmg) · [ZIP](https://github.com/kirwsy/packpilot/releases/download/v0.1.0/Packpilot-v0.1.0-macos-universal.zip) | Arraste o Packpilot para **Aplicativos**. |
| Linux x86_64 | [Debian e Ubuntu](https://github.com/kirwsy/packpilot/releases/download/v0.1.0/Packpilot-v0.1.0-linux-x86_64.deb) · [Portátil](https://github.com/kirwsy/packpilot/releases/download/v0.1.0/Packpilot-v0.1.0-linux-x86_64.tar.gz) | Instale o `.deb` ou extraia o arquivo e execute `./packpilot`. |

A [página da versão 0.1](https://github.com/kirwsy/packpilot/releases/tag/v0.1.0) reúne os seis downloads e os arquivos de verificação SHA-256. A numeração foi reiniciada. Se você usava uma edição anterior, baixe o aplicativo manualmente e substitua o executável com o Packpilot fechado.

<details>
<summary>Instalação no Linux</summary>

Na pasta do download, confira o pacote com `sha256sum --ignore-missing -c SHA256SUMS-linux.txt`. Baixe também o arquivo de verificação para executar esse comando.

- No Debian ou Ubuntu, execute `sudo apt install ./Packpilot-v0.1.0-linux-x86_64.deb`.
- Para usar a versão portátil, execute `tar -xzf Packpilot-v0.1.0-linux-x86_64.tar.gz` e depois `./packpilot`.
- O seletor de arquivos usa o portal XDG do ambiente gráfico. Para guardar chaves de API, instale `secret-tool` (pacote `libsecret-tools` no Debian e Ubuntu) e desbloqueie um cofre compatível com o Secret Service.

</details>

## Primeiros passos

1. Abra **Meus modpacks** e selecione uma instalação detectada ou escolha **+ Novo modpack**. Para importar um pack pronto, arraste um `.mrpack` ou `.zip` para a janela.
2. Clique em **+ Adicionar mods**. A aba **Buscar** usa a versão do Minecraft e o loader do pack selecionado. No Modrinth, filtre por categoria e ordene pelos mais baixados. No CurseForge, procure pelo nome, slug ou ID.
3. Abra **Ver versões**, confira o arquivo e o pack de destino e confirme a instalação. Se o jogo fechar, arraste o `latest.log` ou o relatório de erro para a janela e confira o **Diagnóstico**.

Para usar o chat, selecione um provedor em **Configurações**. Experimente pedir “Confira quais bibliotecas faltam neste modpack”. Quando a IA propuser várias mudanças, revise o plano e selecione as que deseja aplicar.

## Funcionalidades

| Quero… | Onde encontro |
| --- | --- |
| Encontrar mods, modpacks, shaders e texturas | **Buscar** e **Calendário** |
| Atualizar mods, aplicar coleções ou ajustar configurações | **Meus modpacks** |
| Investigar erros, comparar packs ou restaurar uma sessão | **Diagnóstico** |
| Criar e traduzir missões | **Missões** |
| Levar um pack para outro launcher ou enviar um mundo | **Migrar e compartilhar** e **Diagnóstico → Mundos** |
| Hospedar um mundo e acompanhar jogadores | **Servidores** |

Abra uma seção para consultar os controles e exemplos de uso.

<details>
<summary><strong>Início e chat com IA</strong></summary>

Para guardar uma preferência entre modpacks, diga “Lembra que eu sempre prefiro Fabric e Sodium”. Em **Configurações → Memória global da IA**, consulte, edite ou limpe essas informações. Quando houver conflito, vale a preferência específica do modpack.

No chat principal e no chat do modpack, acompanhe a resposta enquanto a IA escreve. Use **Parar** para interromper, **Editar** para corrigir uma pergunta ou **Regenerar** para pedir outra resposta. Reenviar substitui a sequência da conversa a partir daquela pergunta, preserva anexos e mantém as alterações já feitas no jogo.

Em **Configurações** ou na estrela do seletor de IA, escolha um modelo do **Ollama** ou do **LM Studio**. Clique em **Atualizar** depois de baixar ou carregar outro modelo.

Quando a IA propõe duas ou mais alterações de uma vez, o **Plano da IA** permite conferir os detalhes, desmarcar ações e aplicar só as selecionadas. Exclusões de modpacks continuam exigindo confirmação própria.

Descreva o que você quer em português (ou inglês) e o Packpilot executa as etapas automaticamente:
- **Tela inicial redesenhada**: banner panorâmico em pixel art, 8 atalhos rápidos (*Waystones*, *Tecnologia*, *Shaders*, *Texturas*, *Corrigir crash*, *Mudar versão*, *Enviar mundo* e *Criar missões*), feed de mods populares e cartão **Continuar** para retomar seu último modpack.
- **Mods, modpacks, shaders e pacotes de textura** buscados no **Modrinth** e no **CurseForge**, escolhendo a versão compatível com o seu Minecraft e baixando dependências obrigatórias automaticamente.
- **Instalação automática de loaders**: instala e cria perfis isolados de **Fabric**, **Forge** (1.13+) e **NeoForge** (1.20.2+) sem precisar baixar instaladores separados.
- **Ajuste de configurações e shaders por conversa**: peça para mudar opções de mods, arquivos de config ou configurações de shader sem editar texto na mão (com backup antes de alterar).
- **Arraste e solte na janela**: solte `.mrpack`/`.zip` para importar ou anexar, ou arquivos `.log` / `crash-*.txt` para abrir o diagnóstico imediatamente.
- **Rascunhos e conversas organizadas**: rascunhos salvos separadamente por conversa e por modpack, conversas fixadas na barra lateral e preservação do histórico já concluído caso uma resposta da IA seja interrompida.
- **Modos dedicados**: alterne entre *Auto*, *Mods*, *Modpack*, *Pack personalizado*, *Shaders*, *Pacotes de textura*, *Configurações* e *Corrigir crash*.

<p align="center">
  <img src="assets/screenshots/ai-picker.png" alt="Seletor de provedor, modelo e esforço de IA" width="100%" />
</p>

</details>

<details>
<summary><strong>Buscar no Modrinth e no CurseForge</strong></summary>

Abra os detalhes de um mod e clique em **+ Coleção** para guardá-lo em uma coleção existente ou criar uma nova. O Packpilot registra o projeto para buscar a versão compatível com cada pack.

Escolha **Mods**, **Modpacks**, **Shaders** ou **Texturas**. No CurseForge, digite um nome, slug ou ID para consultar até 20 resultados sem precisar de chave de API. No Modrinth, combine categorias e ordene por popularidade, relevância ou data.

- **Pack alvo** preenche a versão do Minecraft e o loader. Você pode mudar ou limpar os filtros. Shaders e texturas usam a versão do jogo, sem filtro de loader.
- **Ver versões** mostra os arquivos compatíveis. Confira o destino e confirme a instalação. O Packpilot cria um backup antes de adicionar o arquivo e registra a operação em **Alterações**. Modpacks completos seguem o fluxo de importação do launcher.
- **Segurança e dependências** inclui avisos sobre possíveis imitações no CurseForge, análise dos JARs e validação dos ZIPs. Se faltar uma biblioteca, abra **Diagnóstico** e escolha **Corrigir bibliotecas ausentes**.

<p align="center">
  <img src="assets/screenshots/catalog.png" alt="Catálogo do Modrinth e CurseForge na aba Buscar" width="100%" />
</p>

</details>

<details>
<summary><strong>Meus modpacks, coleções e configurações</strong></summary>

Detecta automaticamente suas instalações do **Launcher oficial do Minecraft**, **Prism Launcher**, **Modrinth App** e **CurseForge App** (ou qualquer pasta escolhida manualmente):
- Em **Mods → Coleções**, edite kits, adicione observações ou identifique os mods do pack pelos hashes no Modrinth. A tela informa quais arquivos ficaram de fora. **Aplicar neste pack** separa os mods disponíveis para a versão e o loader do perfil dos já instalados, fixados ou indisponíveis. Revise e confirme para criar o backup e instalar.
- Em **Configs → Datapacks & KubeJS**, confira os pacotes globais e de cada mundo. Ative ou desative arquivos ZIP e leia os scripts. No chat do modpack, peça a instalação de um datapack do Modrinth e informe o mundo ou a pasta global. Para receitas e saques, peça um ajuste no KubeJS. Revise o código antes de aprovar. O app verifica delimitadores e guarda a versão anterior em `.modbot-backup`. Essa verificação não garante que o script funcione no jogo.
- Em **Configs**, abra `options.txt` ou arquivos de texto em `config/` e `defaultconfigs/`. A edição visual atende a chaves simples e campos de JSON. Para estruturas complexas, use **Texto completo**. **Restaurar backup** recupera a cópia anterior à primeira edição.
- Em **Shaders → Configurar**, escolha **Leve / FPS**, **Equilibrado** ou **Cinematográfico** e ajuste as opções reconhecidas no ZIP. O perfil equilibrado usa os padrões declarados pelo shader para essas opções. As alterações ficam no arquivo de opções ao lado do ZIP.
- **+ Novo modpack** cria uma instância isolada no launcher oficial ou no Prism. Escolha nome, versão do Minecraft, Fabric, Forge, NeoForge ou Vanilla e, se quiser, a quantidade de RAM. Depois, use **+ Adicionar mods** para abrir a busca com esse pack selecionado.
- **Ativar / desativar mods sem apagar** (alternando `.jar` ↔ `.jar.disabled`) e remover arquivos com confirmação. O que você ou a IA remove fica guardado por pelo menos 7 dias e volta com 1 clique.
- **Chat do modpack integrado**: converse com a IA sobre o modpack selecionado sem sair da aba — ela já conhece pasta, versão, loader, mods instalados e a memória do pack.
- **Atualização em lote segura** via Modrinth: trava o perfil durante a operação, baixa e valida tudo em staging antes de trocar qualquer arquivo e faz rollback automático se algo falhar (sempre pulando downgrades e respeitando mods fixados).
- **Saúde do modpack e FPS**: verifica duplicatas, dependências faltando, conflitos conhecidos e sugere melhorias de desempenho.
- **Pontos de restauração (backups)**: salva snapshots de mods e configs (até 8 por perfil, com backup automático antes de atualizar e proteção especial para a última sessão funcional confirmada).

<p align="center">
  <img src="assets/screenshots/installed.png" alt="Aba Meus modpacks do Packpilot" width="100%" />
</p>
- **Importação** prepara os arquivos em uma pasta temporária. Reserve espaço para essa cópia. Ao reimportar um pack, o Packpilot preserva mundos existentes e configurações personalizadas.
- **Segurança** permite consultar alertas e colocar mods em quarentena. A análise estática pode deixar ameaças passar. Instale apenas mods de fontes confiáveis.

</details>

<details>
<summary><strong>Diagnóstico, recuperação e mundos</strong></summary>

O cabeçalho mostra o ícone, a versão, o loader e a pasta da instância. Use os atalhos para jogar, duplicar o modpack ou abrir **Buscar** com **+ Adicionar mods**. As seis abas reúnem diagnóstico, memória e ajustes, alterações, mundos, comparação e downloads.

- **Diagnóstico e teste por eliminação**: analisa saúde do pack e logs de crash (`latest.log`, `crash-reports` ou qualquer `.log` arrastado), destaca mods suspeitos e permite testar grupos de mods desativados em uma **cópia isolada (sem mundos)** mantendo dependências consistentes.
- **Memória e ajustes**: registre *Objetivo*, *Preferências* e *Soluções anteriores* (enviados automaticamente como contexto para a IA naquele pack), **fixe mods** para impedir remoções ou substituições acidentais e aplique **presets gráficos** em `options.txt` (*FPS*, *Equilíbrio* ou *Qualidade*) com backup prévio.
- **Alterações e sessão funcional**: histórico local de mudanças (suas e da IA) com **desfazer individual** validado por hash SHA-256, além de marcar e restaurar a última sessão que funcionou.
- **Mundos** — confira a miniatura, o nome e a pasta de cada mundo, a versão, o modo de jogo, o indicador de Hardcore, o tamanho, a última partida e o número de backups. Copie a seed, faça um backup ou restaure uma cópia sem sobrescrever o original. Feche o mundo antes de usar **Mandar para amigos** ou **Hospedar como servidor**. O ZIP preserva o inventário do dono em `playerdata/<uuid>.dat` quando há um personagem local.
- **Comparar** separa os mods exclusivos de cada pack e as versões divergentes. Exporte o inventário com SHA-1 e SHA-256 ou abra uma pasta ou um JSON recebido. **Sincronizar faltantes** copia os JARs locais ou consulta o Modrinth pelo SHA-1 e lista os arquivos sem correspondência. A instalação verifica os hashes, analisa os JARs e cria um backup. Os mods divergentes permanecem como estão.
- **Downloads**: acompanha transferências da sessão em tempo real (tamanho, velocidade e barra de progresso) com opção de tentar novamente em caso de falha.

<p align="center">
  <img src="assets/screenshots/diagnose.png" alt="Central de Diagnóstico por modpack do Packpilot" width="100%" />
</p>
- **Recuperar arquivos** permite concluir uma troca interrompida. Feche o jogo antes de recuperar o pack. Se você editou os arquivos depois da interrupção, confira os conflitos manualmente.

</details>

<details>
<summary><strong>Calendário de lançamentos</strong></summary>

Acompanhe lançamentos e atualizações recentes de mods em visão de **Semana** ou **Lista**, salve favoritos e escolha entre enviar o pedido para o chat ou instalar diretamente pelo catálogo compatível com o seu pack.

</details>

<details>
<summary><strong>Missões e traduções</strong></summary>

Crie progressões completas para o seu modpack apenas descrevendo o tema ou o ritmo que você quer:
- **Odyssey Quests (Heracles)** — suporte completo com instalação automática em packs 1.20.1.
- **FTB Quests (SNBT)** — gera capítulos e missões para 1.20.x e 1.21.x validando os itens e entidades reais dos mods instalados no seu pack.
- Para corrigir uma missão, selecione o nó, clique em **Mudar missão…** e edite título, subtítulo, descrição e ícone. No FTB, ajuste também o tamanho. Arraste os nós e escolha **Salvar posições** ou **Descartar posições**.
- **Traduzir missões para PT-BR** mostra a contagem antes de começar. Escolha o capítulo atual ou todos. O app valida os códigos e marcadores de cada lote e só grava após concluir a tradução e criar um backup. Cancele durante a tradução para manter os textos originais.
- No FTB com arquivos de idioma, a tradução vai para `pt_br`, inclusive quando há um arquivo por capítulo. No FTB com textos embutidos e no Heracles, a tradução altera os arquivos de missão.
- **Visualizador gráfico interativo**: navegue pela árvore de missões, capítulos e dependências visualmente dentro do próprio app.

</details>

<details>
<summary><strong>Migrar e compartilhar</strong></summary>

- **Portar modpack para outra versão**: identifica os mods instalados por hash no Modrinth, mostra o que tem versão nova e o que ficou de fora, e monta o perfil portado preservando mundos e configs.
- **Exportar `.mrpack`**: empacota seu perfil no formato oficial do Modrinth com manifest, overrides, configs e missões.
- **Montar pacote de servidor**: separa automaticamente mods exclusivos de cliente (shaders, minimapa, HUD) para gerar uma pasta pronta de servidor.
- **Compartilhar mundo singleplayer**: prepara um `.zip` seguro para enviar a amigos, separando o inventário/personagem do dono para `playerdata/<uuid>.dat`, ignorando arquivos de lock e incluindo um guia passo a passo (`COMO USAR - LEIA PRIMEIRO.txt`).

<p align="center">
  <img src="assets/screenshots/port.png" alt="Aba Migrar e compartilhar do Packpilot" width="100%" />
</p>

</details>

<details>
<summary><strong>Servidores e partidas com amigos</strong></summary>

- **Meus servidores**: crie servidores dedicados a partir de um modpack instalado, do Modrinth, de um `.mrpack` ou do zero — rodando **direto no computador** (baixa o Java certo automaticamente e impede o PC de dormir enquanto ligado) ou via **Docker**. Inclui console ao vivo, comandos rápidos, lista de jogadores, configurações de `server.properties`, auto-restart em caso de queda e início automático com o sistema.
- **Sincronizar clientes** — em servidores Fabric, Forge e NeoForge, compare os JARs ativos por identificador, nome e hash. Mods exclusivos do cliente são opcionais. O `.mrpack` usa `mods/`, `config/`, `defaultconfigs/` e `kubejs/`. Os mods identificados usam links do Modrinth e os demais vão em `overrides/`. O filtro ignora arquivos privados conhecidos e configurações com indícios de credenciais. Revise o conteúdo antes de enviar, especialmente scripts personalizados.
- **Perfil da JVM** — em **Configurações do servidor**, escolha G1GC, Aikar ou ZGC geracional e reinicie. O Aikar ajusta os parâmetros a partir de 12 GB. O ZGC geracional requer Java 21 ou superior. Em versões anteriores, o Packpilot usa G1GC e avisa no console. Vale para Java local e Docker.
- **Pré-geração de chunks** — instale o Chunky com o servidor desligado. Depois de ligar, escolha um raio de 500 a 5.000 blocos e inicie, pause, continue ou cancele a geração. Acompanhe o progresso no console.
- **Paper e Purpur** — crie um servidor do zero em modo direto ou Docker. Em **Plugins**, busque no Modrinth ou Hangar, escolha uma versão compatível e clique em **Instalar**. O Packpilot confere o hash e analisa o JAR. Instale apenas plugins de confiança e reinicie para aplicar as mudanças.
- **Backups** — faça uma cópia agora, ao desligar ou a cada 30 minutos, 1, 3 ou 6 horas com o servidor online no Packpilot. O padrão é manter oito cópias em `.packpilot-server-backups/`. O ZIP inclui o mundo de `level-name`, Nether e End separados quando existirem, propriedades, whitelist, operadores e banidos. Desligue o servidor para restaurar. O app cria outra cópia antes de substituir os arquivos.
- **Atualizar modpack do servidor** — com o servidor desligado, selecione uma pasta de cliente ou um `.mrpack`. Revise os mods que entram, mudam, saem ou ficam de fora. A atualização preserva o mundo e as listas administrativas. Guarde à parte suas personalizações de `mods/`, `config/`, `defaultconfigs/`, `kubejs/`, `scripts/` e `server-overrides/`. Essas pastas são substituídas e ficam fora do backup do mundo.
- **Jogadores e desempenho** — gerencie whitelist, permissões de OP e banimentos. Use **Medir TPS** para consultar o desempenho quando o servidor aceitar o comando. No modo direto, acompanhe também a RAM e a CPU do Java.
- **Jogar sem servidor (LAN pela internet)**: instala o mod gratuito **e4mc** com um clique para abrir seu mundo singleplayer para amigos sem mexer no roteador.
- **Conexão e portas (diagnóstico completo de rede)**:
  - **UPnP inteligente**: identifica a placa de rede local do gateway padrão (evitando que VPNs como Tailscale, ZeroTier ou WSL sequestrem a descoberta) + Plano B que varre todas as placas IPv4 ativas da rede local.
  - **Detecção real de CGNAT**: consulta `GetStatusInfo` e `GetExternalIPAddress` no roteador e compara diretamente com o seu IP público.
  - **Abertura de porta e regras manuais**: abre a porta via UPnP e reconhece conflitos (como erro SOAP `718`) como regra manual já existente, sem acusar falso erro de UPnP.
  - **Firewall do Windows**: audita regras existentes (inclusive Docker e Java) para o perfil de rede atual e libera a porta em um clique.
  - **Teste de fora da rede**: verifica se o servidor está ouvindo localmente e consulta serviços externos de status do Minecraft para confirmar se amigos conseguem entrar.
  - **IPv6 e histórico** — se o IPv4 estiver atrás de CGNAT, amigos com IPv6 podem tentar `[IPv6]:porta` após conferir as regras de entrada. O histórico local guarda endereços, porta, NAT, UPnP, firewall e resultados de escuta e acesso externo em `net_history.json`. O teste externo é manual.
  - **Outras opções** — use o e4mc para abrir um mundo para LAN ou crie uma rede privada com Tailscale ou ZeroTier.
  - **Playit integrado**: orienta e instala o túnel gratuito **Playit** quando a operadora usa CGNAT.
  - **Log técnico completo**: registra placa usada, respostas SSDP, URL do `rootDesc` e códigos HTTP/SOAP na interface e em `logs/rede.log`.

<p align="center">
  <img src="assets/screenshots/server.png" alt="Painel de servidor dedicado do Packpilot" width="100%" />
</p>

</details>

## IAs suportadas

A tradução usa a mesma IA configurada para o chat, via API ou CLI. Os textos das missões são enviados ao provedor escolhido. A memória global fica em `player_memory.json` na pasta de dados do aplicativo e, quando preenchida, acompanha os pedidos do chat.

Você escolhe o provedor e o modelo direto no seletor do chat ou em **Configurações**:

| Modo | Provedores | Como funciona |
| :--- | :--- | :--- |
| **CLI (sua conta, sem chave de API)** | **Gemini / Antigravity (`agy`)**, **Claude (`claude`)**, **ChatGPT (`codex`)**, **OpenCode (`opencode`)** | Usa a autenticação da sua própria assinatura/conta local, com descoberta automática dos modelos disponíveis e seletor de nível de esforço (*effort*). |
| **API / Modelos locais** | **OpenAI**, **Anthropic**, **OpenRouter**, **Gemini API**, **Ollama**, **LM Studio** ou qualquer endpoint compatível | Informe sua chave ou URL local e escolha o modelo que preferir. |

> **Chaves de API** ficam protegidas pelo DPAPI no Windows, pelas Chaves do macOS ou pelo Secret Service no Linux. Ao salvar, o Packpilot migra as chaves antigas. Se o cofre estiver indisponível, as alterações ficam só na sessão e o arquivo anterior é preservado. Abra Configurações para conferir o aviso. Referências de outro sistema não funcionam como chaves.

## Atalhos e preferências

Use **Ctrl+K** para buscar comandos, packs e conversas, **Ctrl+N** para iniciar uma conversa e **Ctrl+,** para abrir as configurações. No macOS, use **Cmd** no lugar de **Ctrl**. Em **Configurações**, escolha português ou inglês, ajuste a escala e o contraste e defina o limite do cache.

## Como compilar

Instale o [Rust](https://rustup.rs/) e execute na raiz do repositório.

```bash
cargo test --locked
cargo build --release --locked
cargo run --release --locked
```

O executável fica em `target/release/`. Consulte o [guia de arquitetura](docs/ARCHITECTURE.md) para localizar as telas, as integrações com launchers e o código de recuperação de arquivos.
