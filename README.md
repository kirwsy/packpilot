<p align="center">
  <img src="assets/icon-128.png" width="84" height="84" alt="Packpilot" />
</p>

<h1 align="center">Packpilot</h1>

<p align="center">
  <strong>Gerencie mods, modpacks, shaders, texturas, missões e servidores de Minecraft usando a sua própria IA.</strong><br />
  Sem mensalidade de IA embutida, sem caçar arquivos manualmente e sem adivinhar versões.
</p>

<p align="center">
  <a href="https://github.com/kirwsy/packpilot/releases/latest"><strong>Baixar última versão (Windows, macOS e Linux)</strong></a>
  ·
  <a href="#funcionalidades">Funcionalidades</a>
  ·
  <a href="#ias-suportadas">IAs suportadas</a>
  ·
  <a href="#como-usar">Como usar</a>
  ·
  <a href="#como-compilar">Compilar do código-fonte</a>
</p>

<p align="center">
  <img src="assets/screenshots/chat.png" alt="Tela inicial do Packpilot" width="100%" />
</p>

---

## Por que o Packpilot?

O **Packpilot** é um aplicativo desktop nativo feito em Rust (`eframe`/`egui` + `wgpu`/DirectX 12) que transforma pedidos em linguagem natural em instalações prontas para jogar no Minecraft — além de reunir catálogo do Modrinth, diagnóstico offline de crashes, backups transacionais, gerenciamento de mundos, missões e servidores em um só lugar. Em vez de pagar por créditos de uma IA fechada ou ficar preso a modelos fracos, você conecta **a IA que já usa** — direto da sua conta via CLI, por chave de API ou rodando localmente.

---

## Funcionalidades

### 1. Início e Chat inteligente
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

### 2. Aba **Buscar** — Modrinth e CurseForge

Abra os detalhes de um mod e clique em **+ Coleção** para guardá-lo em uma coleção existente ou criar uma nova. O Packpilot registra o projeto para buscar a versão compatível com cada pack.

Escolha **Mods**, **Modpacks**, **Shaders** ou **Texturas**. No CurseForge, digite um nome, slug ou ID para consultar até 20 resultados sem precisar de chave de API. No Modrinth, combine categorias e ordene por popularidade, relevância ou data.

- **Pack alvo** preenche a versão do Minecraft e o loader. Você pode mudar ou limpar os filtros. Shaders e texturas usam a versão do jogo, sem filtro de loader.
- **Ver versões** mostra os arquivos compatíveis. Confira o destino e confirme a instalação. O Packpilot cria um backup antes de adicionar o arquivo e registra a operação em **Alterações**. Modpacks completos seguem o fluxo de importação do launcher.
- **Segurança e dependências** inclui avisos sobre possíveis imitações no CurseForge, análise dos JARs e validação dos ZIPs. Se faltar uma biblioteca, abra **Diagnóstico** e escolha **Corrigir bibliotecas ausentes**.

<p align="center">
  <img src="assets/screenshots/catalog.png" alt="Catálogo do Modrinth e CurseForge na aba Buscar" width="100%" />
</p>

### 3. Aba **Meus modpacks** — gerenciamento com um clique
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

### 4. Aba **Diagnóstico** — central completa por modpack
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

### 5. Aba **Calendário** — descobrir novidades
Acompanhe lançamentos e atualizações recentes de mods em visão de **Semana** ou **Lista**, salve favoritos e escolha entre enviar o pedido para o chat ou instalar diretamente pelo catálogo compatível com o seu pack.

### 6. Aba **Missões** — criação e visualizador de Questlines
Crie progressões completas para o seu modpack apenas descrevendo o tema ou o ritmo que você quer:
- **Odyssey Quests (Heracles)** — suporte completo com instalação automática em packs 1.20.1.
- **FTB Quests (SNBT)** — gera capítulos e missões para 1.20.x e 1.21.x validando os itens e entidades reais dos mods instalados no seu pack.
- Para corrigir uma missão, selecione o nó, clique em **Mudar missão…** e edite título, subtítulo, descrição e ícone. No FTB, ajuste também o tamanho. Arraste os nós e escolha **Salvar posições** ou **Descartar posições**.
- **Traduzir missões para PT-BR** mostra a contagem antes de começar. Escolha o capítulo atual ou todos. O app valida os códigos e marcadores de cada lote e só grava após concluir a tradução e criar um backup. Cancele durante a tradução para manter os textos originais.
- No FTB com arquivos de idioma, a tradução vai para `pt_br`, inclusive quando há um arquivo por capítulo. No FTB com textos embutidos e no Heracles, a tradução altera os arquivos de missão.
- **Visualizador gráfico interativo**: navegue pela árvore de missões, capítulos e dependências visualmente dentro do próprio app.

### 7. Aba **Migrar e compartilhar** — portar, exportar e compartilhar
- **Portar modpack para outra versão**: identifica os mods instalados por hash no Modrinth, mostra o que tem versão nova e o que ficou de fora, e monta o perfil portado preservando mundos e configs.
- **Exportar `.mrpack`**: empacota seu perfil no formato oficial do Modrinth com manifest, overrides, configs e missões.
- **Montar pacote de servidor**: separa automaticamente mods exclusivos de cliente (shaders, minimapa, HUD) para gerar uma pasta pronta de servidor.
- **Compartilhar mundo singleplayer**: prepara um `.zip` seguro para enviar a amigos, separando o inventário/personagem do dono para `playerdata/<uuid>.dat`, ignorando arquivos de lock e incluindo um guia passo a passo (`COMO USAR - LEIA PRIMEIRO.txt`).

<p align="center">
  <img src="assets/screenshots/port.png" alt="Aba Migrar e compartilhar do Packpilot" width="100%" />
</p>

### 8. Aba **Servidores** — hospede no seu PC ou jogue sem servidor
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

---

## IAs suportadas

A tradução usa a mesma IA configurada para o chat, via API ou CLI. Os textos das missões são enviados ao provedor escolhido. A memória global fica em `player_memory.json` na pasta de dados do aplicativo e, quando preenchida, acompanha os pedidos do chat.

Você escolhe o provedor e o modelo direto no seletor do chat ou em **Configurações**:

| Modo | Provedores | Como funciona |
| :--- | :--- | :--- |
| **CLI (sua conta, sem chave de API)** | **Gemini / Antigravity (`agy`)**, **Claude (`claude`)**, **ChatGPT (`codex`)**, **OpenCode (`opencode`)** | Usa a autenticação da sua própria assinatura/conta local, com descoberta automática dos modelos disponíveis e seletor de nível de esforço (*effort*). |
| **API / Modelos locais** | **OpenAI**, **Anthropic**, **OpenRouter**, **Gemini API**, **Ollama**, **LM Studio** ou qualquer endpoint compatível | Informe sua chave ou URL local e escolha o modelo que preferir. |

> **Chaves de API** ficam protegidas pelo DPAPI no Windows, pelas Chaves do macOS ou pelo Secret Service no Linux. Ao salvar, o Packpilot migra as chaves antigas. Se o cofre estiver indisponível, as alterações ficam só na sessão e o arquivo anterior é preservado. Abra Configurações para conferir o aviso. Referências de outro sistema não funcionam como chaves.

---

## Modrinth e CurseForge, sem chave

Mods, shaders, pacotes de textura e modpacks vêm do **Modrinth** e do **CurseForge**, sem nenhuma chave: do CurseForge o app baixa pelo CDN público de arquivos dele. Todo `.jar` baixado passa pela verificação de segurança do app. As bibliotecas da FTB (FTB Library, Quests, Teams, Chunks…) que alguns modpacks prontos precisam são baixadas do servidor oficial da FTB. Os modpacks que você já tem no app do CurseForge continuam aparecendo e abrindo normalmente.

---

## Legenda

| Símbolo | Significado |
| :--- | :--- |
| **Saúde do modpack** verde / laranja / vermelho | Tudo certo / avisos / problemas que podem causar crash |
| ✖ (vermelho) | Problema que faz o jogo fechar (biblioteca faltando, mod duplicado, loader errado) |
| • (laranja) | Aviso (por exemplo, shader sem Iris) |
| 🔧 **Completar sozinho (sem chave)** | Baixa as bibliotecas que faltam sem remover nada |
| `.jar.disabled` | Mod desativado (não apagado) |

---

## Novidades da versão 1.0.0

- **Diagnóstico** separa a versão de biblioteca exigida por um mod da versão do loader. Confira o arquivo responsável e procure atualizações antes de fazer mudanças.
- **Importações** preparam os arquivos de packs do Modrinth e CurseForge em pasta temporária. Uma falha de download no manifesto interrompe o processo antes da instalação do loader. Reserve espaço em disco para essa cópia. Na reimportação, mundos existentes e arquivos de configuração personalizados são preservados.
- **Recuperação** identifica trocas interrompidas de arquivos gerenciadas pelo Packpilot. Feche o jogo e use **Recuperar arquivos**. Se preferir **Mais tarde**, volte pelo Diagnóstico. Edições posteriores que conflitem com a recuperação exigem revisão manual.
- Novas traduções, testes de migração da 0.9.5 e validação de instalação em um perfil temporário do Prism.

## Novidades da versão 0.9.5 (Release Candidate)

O escopo da v1.0 está congelado. Esta versão corrige o corte da barra lateral em janelas baixas e impede que coordenadas inválidas de missões FTB e Heracles prejudiquem o mapa.

- Testes de interface cobrem nove telas, o guia inicial, a paleta de comandos e o aviso de atualização em 48 combinações de tamanho, escala, idioma e aparência.
- Testes determinísticos exercitam arquivos malformados e verificam a leitura de dados antigos e a restauração de backups.
- O [checklist da Release Candidate](docs/RELEASE_CANDIDATE.md) explica como reproduzir as verificações e capturar as telas em uma pasta temporária.

## Novidades da versão 0.9.0

- **Atualizações do Packpilot** — Use **Atualizar agora (SHA-256)** no aviso ou procure uma versão em **Configurações → Verificar atualizações**. Para rebaixar, escolha **Instalar outra versão / Rebaixar**, consulte o número da versão e confirme o destino. O download pode ser cancelado. O Packpilot bloqueia a instalação se faltar o SHA-256 ou se o arquivo divergir. A versão portátil reinicia no Windows e no Linux quando a pasta permite a troca. No macOS, abra o pacote verificado e substitua o app pelo Finder. Em instalações de sistema, siga a orientação para instalar manualmente.
- **Guia inicial** — Na primeira execução, escolha idioma e aparência, confira os launchers e conecte a IA. Você pode pular qualquer etapa e usar **Reabrir guia inicial** em Configurações ou **Ctrl+K**. Quem já tem configurações salvas continua direto no app.
- **Pacote de suporte local** — Em **Diagnóstico**, **Configurações** ou **Ctrl+K**, escolha **Exportar pacote de suporte (.zip)**. O arquivo reúne dados de sistema, cache, perfis, contagens de mods, histórico de rede filtrado e trechos sanitizados de logs. Conversas, anexos, mundos, saves e credenciais ficam de fora. Revise o ZIP antes de compartilhá-lo. O app não o envia automaticamente.

## Novidades da versão 0.8.5

- **Cache persistente de metadados de `.jar`**: os dados extraídos dos mods (`fabric.mod.json`, `mods.toml`, `neoforge.mods.toml`) agora ficam salvos em disco por caminho, tamanho e data de modificação (`jar_meta_cache.json`), evitando reabrir centenas de arquivos inalterados ao inspecionar packs grandes.
- **Gerenciador de cache em disco (LRU)**: em **Configurações → Cache e desempenho**, acompanhe o espaço usado por ícones e metadados, defina um limite entre **64 MB e 1 GB** (com limpeza automática dos arquivos mais antigos ao iniciar) ou use **Limpar cache** (também disponível via **Ctrl+K**) sem tocar em configurações, conversas ou backups.
- **Listas virtualizadas**: o console do servidor (até 3.000 linhas com botão **Copiar log**), o histórico de alterações, as comparações entre packs e as listas longas de atualizações agora renderizam apenas as linhas visíveis na tela (`show_rows`).
- **Escala da interface e Alto contraste (WCAG AAA)**: ajuste a escala entre **90% e 125%** em **Configurações**, pela paleta de comandos ou pelos atalhos **Ctrl +**, **Ctrl -** e **Ctrl 0**, e ative o modo **Alto contraste** nos temas escuro e claro com bordas reforçadas e contraste mínimo 7:1 validado em testes.

## Novidades da versão 0.8.0

- Em **Configurações → Idioma / Language**, escolha Português (Brasil), English ou detecção automática. A interface muda na hora e a próxima resposta da IA segue o idioma escolhido.
- Use **Ctrl+K** ou o botão **Comandos** para buscar páginas, modpacks, diagnósticos, conversas e servidores. A busca aceita palavras sem acentos. Navegue com ↑ e ↓, execute com Enter e feche com Esc.
- A paleta também permite alterar o tema ou o idioma, criar um modpack e abrir as coleções ou o seletor de IA.
- Fora dos campos de texto, **Ctrl+N** inicia uma conversa, **Ctrl+1** a **Ctrl+8** seguem a ordem do menu e **Ctrl+,** abre as configurações. No macOS, use **Cmd** no lugar de Ctrl.
- O tema claro ganhou bordas mais definidas e maior contraste em avisos, mapas e missões.

## Novidades da versão 0.7.5

- **Linux** ganhou seletores de arquivos e pastas, pacotes para x86_64 e detecção de instâncias do ATLauncher, Prism Launcher e Modrinth App, inclusive via Flatpak.
- **macOS** agora mostra o uso de CPU e RAM no monitor da tela inicial.
- **Meus modpacks → Segurança** permite isolar mods com alertas, restaurar após conferir o SHA-256 ou excluir com confirmação. A quarentena fica em `.packpilot-backups/quarantine/`, fora da pasta de mods. A restauração preserva qualquer arquivo que já esteja no destino.
- **Exportar relatório** salva em Markdown ou JSON a data, o nome do pack, os hashes, os alertas e a contagem de arquivos idênticos aos do Modrinth. Confira os nomes dos mods e do pack antes de compartilhar.
- A verificação procura novos sinais de roubo de dados e execução de comandos. A importação bloqueia caminhos inseguros, expansão acima de 8 GiB, compressão extrema e executáveis nas pastas de substituições. A análise estática não garante que um mod seja seguro.

## Novidades da versão 0.7.0

- A interface, a integração com os quatro launchers e o suporte a missões foram divididos em módulos menores. Seus perfis, backups e missões continuam nos mesmos locais.
- As variáveis de ambiente agora usam `PACKPILOT_*`. Scripts com `MBL_*` continuam funcionando. Se as duas versões estiverem definidas, `PACKPILOT_*` tem prioridade.
- O [guia de arquitetura](docs/ARCHITECTURE.md) mostra onde ficam as telas, o agente de IA, os servidores e a recuperação de arquivos.

---

## Novidades da versão 0.6.5

- **Central de Mundos** reúne os saves com miniaturas, seed e backups. Abra **Novo servidor** com o modpack e o mundo já selecionados ou gere um ZIP para os amigos.
- **Sincronizar clientes** compara os mods do servidor com os de uma instalação local e gera um pacote Modrinth para compartilhar.
- **Conexão e portas** mostra o IPv6 público quando confirmado, reconhece VPNs e guarda as últimas dez verificações neste computador.
- **Desempenho** inclui perfis da JVM e controles do Chunky para preparar o terreno antes da partida.

## Novidades da versão 0.6.0

**Servidores v2** reúne a administração do servidor na mesma tela do console.

- Crie servidores Paper e Purpur e instale plugins pelo painel ou pelo chat.
- Programe backups, ajuste quantas cópias manter e confirme a restauração com o servidor desligado.
- Confira as mudanças do modpack antes de atualizar o servidor.
- Gerencie os jogadores e acompanhe o tempo ligado, a memória, a CPU e as medições de TPS e MSPT.

## Novidades da versão 0.5.5

- **Missões** ganhou edição de ícone, tamanho no FTB e posições com backup automático.
- **Tradução para PT-BR** por capítulo ou livro inteiro, com progresso e cancelamento.
- **Datapacks & KubeJS** em Meus modpacks, com instalação e edição assistidas pelo chat.
- **Memória global da IA** para loader, versão do Minecraft, mods favoritos, estilo de jogo e hardware.

## Novidades da versão 0.5.0

- **Respostas em tempo real** nos dois chats, conforme o suporte do provedor. Se a conexão cair antes do primeiro trecho ou o serviço estiver temporariamente indisponível, o Packpilot tenta novamente até duas vezes.
- **Editar e Regenerar** permitem retomar uma pergunta anterior com seus anexos.
- **Modelos locais** aparecem automaticamente nas Configurações e no seletor rápido de IA.
- **Plano da IA** reúne alterações para você aprovar, ajustar ou cancelar antes da execução.
- **Cinco novas ferramentas** permitem consultar e atualizar a memória do pack, diagnosticar falhas, desfazer uma alteração registrada e aplicar um perfil gráfico com backup. Experimente pedir “O que mudou desde a última vez que funcionou?” ou “Aplique o perfil de FPS”. A reversão verifica o SHA-256 do arquivo e respeita os mods fixados.

## Novidades da versão 0.4.5

- **Configs** reúne os arquivos do jogo e dos mods. Filtre por nome, edite campos ou use **Texto completo** e confira as linhas alteradas antes de salvar.
- **Shaders** ganhou controles por pacote e três perfis de qualidade. Você pode conferir os valores atuais e os padrões do shader antes de aplicar.
- **Sincronizar faltantes** permite selecionar mods de outra pasta ou de um inventário JSON, com opção de ignorar os mods só de cliente.
- **Coleções** permite reutilizar uma seleção de mods em vários packs. Comece com os kits de FPS ou de qualidade de vida, ou monte o seu.

## Novidades da versão 0.4.0

- **Buscar** reúne Modrinth e CurseForge em um catálogo de mods, modpacks, shaders e texturas. O **Pack alvo** preenche os filtros para a sua instância.
- **+ Novo modpack** cria um perfil isolado no launcher oficial ou no Prism, com versão, loader e RAM à escolha.
- **Diagnóstico** ganhou um cabeçalho com ações rápidas e seis abas. Os atalhos de instalação levam ao catálogo com o pack selecionado.

## Novidades da versão 0.3.5

- **Diagnóstico offline.** O Packpilot reconhece erros de Java, memória, dependências, mods gráficos, mixins, loader e arquivos corrompidos. As sugestões aparecem sem gastar tokens. Se você escolher **Resolver com a IA**, essas pistas acompanham o diagnóstico.
- **Prévia da restauração.** Antes de voltar a um backup ou à última sessão funcional, confira quais mods serão restaurados, removidos ou alterados, inclusive os que vão mudar de estado.
- **Mapa dos mods.** Filtre por bibliotecas, mods só de cliente ou problemas. Selecione um mod para acompanhar a cadeia de dependências, fixar, ativar, desativar ou buscar no Modrinth.
- **Calendário conectado.** Use **Meus packs ou compatíveis** para encontrar projetos instalados ou que listam a versão do Minecraft e o loader do perfil ativo. Confira a compatibilidade da versão específica antes de instalar.
- **macOS.** Ajustamos a liberação do bloqueio entre operações consecutivas de backup e a compilação com avisos tratados como erros.

## Novidades da versão 0.3.0

- **Catálogo global do Modrinth (aba Buscar)**: navegue, filtre por versão/loader/categoria e instale mods e modpacks direto no app com confirmação e backup automático.
- **Central de Diagnóstico por pack + "Resolver com a IA"**: memória e notas por modpack para a IA, mods fixados, marcação/restauração da última sessão funcional, histórico com desfazer individual (SHA-256), diagnóstico de crash com teste em cópia isolada sem mundos, presets gráficos (`options.txt`), backup/restauração individual de mundos, comparação de packs, painel de downloads ao vivo e botão **Resolver com a IA** direto nos problemas encontrados.
- **Indicador global de atividade na barra lateral**: acompanhe downloads, atualizações e operações em andamento com progresso em tempo real de qualquer aba.
- **Atualizações e instalações transacionais**: trava por perfil, staging antes da substituição, rollback automático em falhas e proteção contra symlinks/junctions.
- **Chaves de API protegidas com DPAPI no Windows** e gravação atômica de configurações e conversas.
- **Tela inicial e chat renovados**: novo banner panorâmico em pixel art, ícones em pixel art nos atalhos, status de conexão da IA mais claro no boot, rascunhos separados por conversa/pack, conversas fixadas e roteamento inteligente ao arrastar `.mrpack`, `.zip` ou logs de crash para a janela.
- **Polimento visual e técnico**: badge *só cliente* no Mapa de Mods, tamanho real dos nós de missão no visualizador de FTB Quests, preview de notas no aviso de atualização e CI automatizado em Windows, macOS e Linux.

## Novidades da versão 0.2.1

- **Chat do modpack dentro da aba Meus modpacks**: converse com a sua IA sobre o modpack selecionado sem sair da aba — a IA já conhece a pasta, a versão, o loader e os mods instalados.
- **Visual novo, estilo painel**: menu na lateral esquerda (páginas, conversas recentes, suas instâncias do Minecraft e a IA em uso), início com números rápidos (instâncias, mods, conversas, memória) e, em telas largas, um Monitor ao vivo de processador e memória com dicas.
- **Início mais limpa e fonte nova**: IBM Plex Sans no app inteiro, números no formato brasileiro, título fixo e destaque com a sua instância.
- **Excluir modpack com mais segurança**: a IA só apaga a pasta de um modpack de verdade (nunca a sua pasta pessoal, Documentos, Downloads ou as pastas dos launchers) e o app pede a sua confirmação numa janela antes de apagar.
- **CurseForge sem chave**: a IA busca e instala mods e modpacks do CurseForge pelo CDN público, sem precisar colar chave nenhuma (o botão da chave saiu).

## Novidades da versão 0.2.0

- **Modpacks prontos não são mais "consertados" apagando mods**: a IA completa o que falta em vez de remover.
- **Bibliotecas faltando instaladas sozinhas, sem chave**: logo depois de instalar um modpack e pelo botão **Completar sozinho** na Saúde do modpack.
- **Modpacks originais do CurseForge** instalados pelo Prism (com a chave conectada).
- **Troca da versão do NeoForge** pela IA quando um mod pede uma mais nova, e aviso disso na Saúde do modpack.
- **Correções feitas na instância do Prism não são mais desfeitas** ao abrir o jogo.

---

## Como usar

### Windows
1. Quando a versão estiver publicada, acesse a página de [**Releases**](https://github.com/kirwsy/packpilot/releases/latest) e baixe **`Packpilot-v0.9.5-windows-x64.exe`** (ou o `.zip`).
2. Abra o executável diretamente — não precisa instalar.

### macOS (Apple Silicon M1–M4 e Intel)
1. Quando a versão estiver publicada, acesse a página de [**Releases**](https://github.com/kirwsy/packpilot/releases/latest) e baixe **`Packpilot-v0.9.5-macos-universal.dmg`** (ou o `.zip`).
2. Abra o `.dmg` e arraste o **Packpilot.app** para a pasta **Aplicativos** (*Applications*).
3. Na primeira vez que abrir, se o macOS avisar sobre desenvolvedor não identificado, clique com o botão direito em **Packpilot.app** → **Abrir** → **Abrir** (ou em *Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim*).

### Linux (x86_64)
1. Quando a versão estiver publicada, baixe `Packpilot-v0.9.5-linux-x86_64.deb` ou `Packpilot-v0.9.5-linux-x86_64.tar.gz` e `SHA256SUMS-linux.txt`. Na pasta do download, confira o arquivo com `sha256sum --ignore-missing -c SHA256SUMS-linux.txt`.
2. No Debian ou Ubuntu, use `sudo apt install ./Packpilot-v0.9.5-linux-x86_64.deb`. Para a versão portátil, use `tar -xzf Packpilot-v0.9.5-linux-x86_64.tar.gz` e execute `./packpilot`.
3. Para escolher arquivos, use o portal XDG do seu ambiente gráfico. Para salvar chaves, instale o `secret-tool` (pacote `libsecret-tools` no Debian e Ubuntu) e desbloqueie um cofre compatível com Secret Service na sessão D-Bus.

### Primeiros passos
- Clique no seletor de IA no canto inferior direito do chat (ou em **Configurações**) para conectar sua IA preferida.
- Se um modpack fechar ao abrir: abra **Diagnóstico** (ou arraste o `.log`/`crash-*.txt` para a janela), ou peça no chat "meu modpack está crashando".
- Use **Buscar** para instalar mods, modpacks, shaders e texturas do Modrinth ou CurseForge, digite o que deseja no chat ou explore **Meus modpacks**, **Calendário**, **Diagnóstico**, **Migrar e compartilhar**, **Servidores** e **Missões**.

---

## Como compilar

Requisitos: [Rust](https://rustup.rs/) (edition 2021).

```bash
# Compilar versão de produção
cargo build --release

# Executar em produção
cargo run --release

# Rodar os testes automatizados
cargo test
```

> **Nota de renderização no Windows**: o Packpilot usa `wgpu` (DirectX 12 no Windows, Metal no macOS, Vulkan no Linux) com sincronização vertical para uma interface fluida e sem flicker, inclusive em monitores de alta taxa de atualização (144Hz–240Hz / G-Sync).
