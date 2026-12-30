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

Baixe o pacote e o arquivo `SHA256SUMS-linux.txt` para a mesma pasta. Nela, execute `sha256sum --ignore-missing -c SHA256SUMS-linux.txt` para conferir o download.

- No Debian ou Ubuntu, execute `sudo apt install ./Packpilot-v0.1.0-linux-x86_64.deb`.
- Para usar a versão portátil, execute `tar -xzf Packpilot-v0.1.0-linux-x86_64.tar.gz` e depois `./packpilot`.
- O seletor de arquivos usa o portal XDG do ambiente gráfico. Para guardar chaves de API, instale `secret-tool` (pacote `libsecret-tools` no Debian e Ubuntu) e desbloqueie um cofre compatível com o Secret Service.

</details>

## Primeiros passos

Na primeira abertura, o **Guia inicial** ajuda a escolher o idioma e o tema, conferir os launchers detectados e conectar uma IA. Você pode pular qualquer etapa. Se já tiver configurações salvas, o app abre direto no painel. Para rever o guia, procure **Reabrir guia inicial** em **Configurações** ou com **Ctrl+K**.

1. Abra **Meus modpacks** e selecione uma instalação detectada ou escolha **+ Novo modpack**. Para importar um pack pronto, arraste um `.mrpack` ou `.zip` para a janela.
2. Clique em **+ Adicionar mods**. A aba **Buscar** usa a versão do Minecraft e o loader do pack selecionado. No Modrinth, filtre por categoria e ordene pelos mais baixados. No CurseForge, procure pelo nome, slug ou ID.
3. Abra **Ver versões**, confira o arquivo e o pack de destino e confirme a instalação. Se o jogo fechar, arraste o `latest.log` ou o relatório de erro para a janela e confira o **Diagnóstico**.

## Funcionalidades

| Quero… | Ir para |
| --- | --- |
| Pedir mudanças, guardar preferências ou revisar um plano | [Início e chat](#início-e-chat) |
| Encontrar projetos populares ou compatíveis com meu pack | [Catálogo e calendário](#catálogo-e-calendário) |
| Criar, importar ou atualizar uma instância | [Meus modpacks](#meus-modpacks) |
| Reutilizar mods, editar arquivos e ajustar gráficos | [Coleções, configs e shaders](#coleções-configs-e-shaders) |
| Conferir os arquivos que baixei e isolar um mod | [Segurança e quarentena](#segurança-e-quarentena) |
| Descobrir por que o jogo fechou ou desfazer uma mudança | [Diagnóstico e recuperação](#diagnóstico-e-recuperação) |
| Salvar um mundo ou comparar duas instalações | [Mundos e comparação de packs](#mundos-e-comparação-de-packs) |
| Criar e traduzir uma árvore de missões | [Missões e traduções](#missões-e-traduções) |
| Trocar a versão do Minecraft, exportar ou enviar um pack | [Migrar e compartilhar](#migrar-e-compartilhar) |
| Hospedar uma partida ou resolver problemas de conexão | [Servidores](#servidores) e [Conexão e portas](#conexão-e-portas) |
| Configurar um provedor ou rodar um modelo no PC | [IAs suportadas](#ias-suportadas) |
| Personalizar a interface ou liberar espaço | [Atalhos e preferências](#atalhos-e-preferências) |
| Atualizar o aplicativo ou preparar um relatório | [Atualizações e suporte](#atualizações-e-suporte) |

### Início e chat

A tela inicial mostra quantas instâncias, mods e conversas você tem, a memória do computador e os projetos populares do Modrinth. Use **Continuar** para retomar o último modpack. Em janelas largas, o monitor mostra CPU, RAM e dicas de uso, inclusive no macOS.

A barra lateral reúne páginas, conversas fixadas e recentes, instâncias e o estado da conexão com a IA. O indicador de atividade acompanha downloads, instalações e atualizações enquanto você navega por outras abas. A barra se adapta a janelas baixas. A interface usa IBM Plex Sans, números localizados e atalhos em pixel art para *Waystones*, *Tecnologia*, *Shaders*, *Texturas*, *Corrigir crash*, *Mudar versão*, *Enviar mundo* e *Criar missões*.

| Pedido no chat | O que o Packpilot faz |
| --- | --- |
| “Monte um pack de exploração com Fabric.” | Procura mods, escolhe arquivos compatíveis e resolve dependências obrigatórias. |
| “Lembre que prefiro Fabric e Sodium.” | Guarda preferências de loader, versão do jogo, mods, estilo de jogo e hardware. |
| “O que mudou desde a última vez que funcionou?” | Consulta o histórico e a memória da instância e ajuda a diagnosticar falhas. |
| “Aplique o perfil de FPS.” | Ajusta as opções gráficas com backup. Também pode editar configs de mods e shaders. |
| “Desfaça a última alteração.” | Verifica o SHA-256 do arquivo antes de reverter a operação registrada e respeita os mods fixados. |

- **Contexto do chat** — use o chat principal para começar um projeto ou o chat de **Meus modpacks** para trabalhar na instância selecionada. Nesse caso, a IA já conhece a pasta, a versão, o loader e os mods instalados.
- **Modos** — escolha *Auto*, *Mods*, *Modpack*, *Pack personalizado*, *Shaders*, *Pacotes de textura*, *Configurações* ou *Corrigir crash*. Arraste um `.mrpack` ou `.zip` para importar ou anexar e um `.log` ou `crash-*.txt` para abrir o diagnóstico.
- **Respostas em tempo real** — acompanhe a resposta nos dois chats quando o provedor permitir. Se a conexão cair antes do primeiro trecho ou o serviço estiver temporariamente indisponível, o app tenta novamente até duas vezes.
- **Parar, Editar e Regenerar** — interrompa uma resposta ou retome uma pergunta com seus anexos. Reenviar substitui a conversa a partir daquela pergunta e mantém as alterações já feitas no jogo. Cada conversa e cada pack têm rascunho próprio. O histórico concluído fica salvo se a resposta parar.
- **Plano da IA** — quando a IA propõe várias alterações, confira os detalhes, desmarque ações e aprove apenas as desejadas ou cancele o plano. Excluir um modpack exige confirmação separada.
- **Memória** — em **Configurações → Memória global da IA**, consulte, edite ou apague preferências. A IA também pode ler e atualizar a memória de cada pack. Uma preferência específica do modpack tem prioridade sobre a global.

### Catálogo e calendário

Abra **Buscar** e escolha **Mods**, **Modpacks**, **Shaders** ou **Texturas**. A busca manual funciona sem configurar uma IA ou fornecer uma chave do catálogo.

| Origem | Como procurar |
| --- | --- |
| **Modrinth** | Explore os mais baixados, combine categorias e ordene por popularidade, relevância ou data. |
| **CurseForge** | Pesquise pelo nome, slug ou ID para consultar até 20 resultados. O app usa a distribuição pública de arquivos e integra a instalação de modpacks com o Prism. |

1. Selecione **Pack alvo** para preencher a versão do Minecraft e o loader. Você pode ajustar ou limpar os filtros. Shaders e texturas usam apenas a versão do jogo.
2. Abra **Ver versões** para conferir os arquivos compatíveis e o destino. Para guardar um mod para depois, use **+ Coleção** em seus detalhes.
3. Confirme a instalação. Ao adicionar um arquivo ao perfil, o app cria um backup e registra a operação em **Alterações**. Modpacks completos seguem o fluxo de importação do launcher.

O **Calendário** exibe lançamentos e atualizações por **Semana** ou em **Lista**. Marque favoritos e use **Meus packs ou compatíveis** para ver projetos instalados ou que anunciam a versão do Minecraft e o loader do perfil ativo. Confira a compatibilidade do arquivo específico antes de instalar pelo catálogo ou enviar o pedido ao chat.

![Busca de projetos no Modrinth e no CurseForge](assets/screenshots/catalog.png)

### Meus modpacks

O Packpilot procura instâncias do **Launcher oficial**, **Prism Launcher**, **Modrinth App**, **CurseForge App** e **ATLauncher**. No Linux, reconhece também instalações Flatpak do Prism, Modrinth e ATLauncher. Você pode indicar uma pasta manualmente.

- **Criar** — em **+ Novo modpack**, escolha o launcher oficial ou o Prism, nome, versão do Minecraft, loader e RAM. É possível criar um perfil Vanilla ou instalar automaticamente Fabric, Forge (1.13+) e NeoForge (1.20.2+) em instâncias isoladas. Use **+ Adicionar mods** para buscar com o perfil selecionado.
- **Importar** — o app prepara packs do Modrinth e do CurseForge em uma pasta temporária. Reserve espaço para essa cópia. Se um download do manifesto falhar, o processo para antes de instalar o loader. Ao reimportar, o app preserva mundos existentes e configurações personalizadas.
- **Completar dependências** — depois de instalar um pack pronto, o app procura bibliotecas faltantes e tenta completar o conjunto preservando os mods originais. Na saúde do pack, use **Completar sozinho (sem chave)**. Bibliotecas da FTB podem vir do servidor oficial da FTB. O Prism mantém as correções ao abrir o jogo.
- **Ativar, desativar ou remover** — desativar troca `.jar` por `.jar.disabled`. A remoção pede confirmação. Mods, shaders e texturas removidos por você ou pela IA ficam disponíveis para recuperação por pelo menos sete dias.
- **Atualizar em lote** — o Modrinth fornece as versões compatíveis. O app mantém os mods fixados, evita retrocessos de versão e bloqueia alterações simultâneas no perfil. Baixa e valida os arquivos em uma pasta temporária antes da troca e reverte as mudanças se a operação falhar.
- **Excluir uma instância** — a IA só pode solicitar a exclusão de uma pasta reconhecida como modpack. A pasta pessoal, Documentos, Downloads e as raízes dos launchers ficam protegidas. Confira o caminho na janela de confirmação.

![Instâncias e mods instalados](assets/screenshots/installed.png)

### Coleções, configs e shaders

- **Mods → Coleções** — comece com os kits de FPS ou qualidade de vida, crie uma seleção com notas ou identifique os mods de um pack por hash no Modrinth. Confira os arquivos sem correspondência. **Aplicar neste pack** separa os compatíveis dos já instalados, fixados ou indisponíveis. Revise a seleção e confirme para criar um backup e instalar.
- **Configs** — filtre pelo nome e abra `options.txt` ou arquivos de texto em `config/` e `defaultconfigs/`. Edite chaves simples e campos JSON no formulário ou use **Texto completo**. Confira as linhas alteradas antes de salvar. **Restaurar backup** recupera a cópia anterior à primeira edição.
- **Shaders → Configurar** — compare os valores atuais com os padrões do pacote. Escolha **Leve / FPS**, **Equilibrado** ou **Cinematográfico** e ajuste as opções reconhecidas no ZIP. O perfil equilibrado usa os padrões declarados pelo shader. As mudanças ficam no arquivo de opções ao lado do ZIP.
- **Configs → Datapacks & KubeJS** — consulte pacotes globais e de cada mundo, ative ou desative ZIPs e leia scripts. Pelo chat, peça um datapack do Modrinth e informe o mundo ou a pasta global. Para ajustar receitas e saques, revise o código KubeJS proposto antes de aprovar. O app verifica delimitadores e guarda a versão anterior em `.modbot-backup`. Teste o script no jogo.

### Segurança e quarentena

O catálogo sinaliza possíveis imitações no CurseForge. A análise dos JARs procura indícios de roubo de dados e execução de comandos. A validação dos ZIPs rejeita caminhos inseguros, expansão acima de 8 GiB, compressão extrema e executáveis nas pastas de substituições. As operações de arquivos incluem proteções contra links simbólicos e junções de diretórios.

Em **Meus modpacks → Segurança**, consulte os alertas e escolha o que fazer com cada arquivo.

- **Quarentena** move o mod para `.packpilot-backups/quarantine/`, fora da pasta de mods. A restauração confere o SHA-256 e preserva arquivos que já ocupam o destino. A exclusão exige confirmação.
- **Exportar relatório** gera Markdown ou JSON com data, nome do pack, hashes, alertas e quantidade de arquivos idênticos aos do Modrinth. Confira os nomes antes de compartilhar.

A análise estática pode deixar ameaças passar. Instale e restaure apenas mods de fontes em que você confia.

### Diagnóstico e recuperação

O cabeçalho identifica a instância por ícone, pasta, versão do jogo e loader. Use os atalhos para jogar, duplicar o pack ou abrir a busca em **+ Adicionar mods**. A central tem seis abas para investigar problemas, ajustar o perfil e acompanhar operações.

**Se o jogo fecha ao abrir**

1. Arraste `latest.log` ou um arquivo de `crash-reports` para a janela. O **diagnóstico offline** reconhece problemas de Java, memória, bibliotecas, mods gráficos, mixins, loader e arquivos corrompidos. Essa análise funciona sem consumir tokens.
2. Confira a **Saúde do modpack**. Verde indica que a checagem passou, laranja indica avisos e vermelho destaca falhas que podem impedir a abertura. Veja duplicatas, conflitos conhecidos e sugestões de desempenho. O painel distingue a versão exigida de uma biblioteca da versão do loader e aponta o arquivo responsável.
3. Use **Corrigir bibliotecas ausentes** quando faltar uma dependência. Se um mod exigir um NeoForge mais recente, confira o requisito e peça à IA para ajustar o loader mantendo a versão do jogo. **Resolver com a IA** envia as pistas do diagnóstico junto com o pedido.
4. Abra o **Mapa dos mods** e filtre por **Bibliotecas**, **Só cliente** ou **Problemas**. Selecione um mod para seguir a cadeia de dependências, fixá-lo, ativá-lo, desativá-lo ou buscá-lo no Modrinth. Se ainda houver dúvida, o **teste por eliminação** desativa grupos em uma cópia isolada, sem mundos, preservando as dependências necessárias.

**Para voltar a uma configuração que funcionava**

- Em **Memória e ajustes**, registre o objetivo, as preferências e as soluções anteriores para orientar a IA. Fixe mods para protegê-los de remoções e trocas. Os perfis **FPS**, **Equilíbrio** e **Qualidade** ajustam `options.txt` com backup prévio.
- Em **Alterações**, veja o que você e a IA mudaram. Desfaça uma operação individual após a conferência do SHA-256 ou marque a última sessão funcional para restaurá-la depois.
- Os **pontos de restauração** guardam até oito cópias de mods e configurações por perfil, com backup antes das atualizações e proteção para a última sessão funcional confirmada. A prévia mostra os mods que serão restaurados, removidos, alterados, ativados ou desativados. Os mundos têm backups próprios.
- Se uma troca de arquivos for interrompida, feche o jogo e use **Recuperar arquivos**. Se escolher **Mais tarde**, retome pelo Diagnóstico. Revise manualmente os conflitos com edições feitas depois da interrupção.

![Diagnóstico e recuperação de uma instância](assets/screenshots/diagnose.png)

### Mundos e comparação de packs

- **Mundos** — veja miniatura, nome, pasta, versão, modo de jogo, indicador de Hardcore, tamanho, última partida e quantidade de backups. Copie a seed, faça um backup individual ou restaure uma cópia sem sobrescrever o original. Feche o mundo antes de usar **Mandar para amigos** ou **Hospedar como servidor**. A segunda opção abre **Novo servidor** com o mundo e o pack já selecionados.
- **Comparar** — veja os mods exclusivos de cada pack e as versões divergentes. Exporte o inventário com SHA-1 e SHA-256 ou abra uma pasta ou um JSON recebido. Em **Sincronizar faltantes**, selecione o que copiar e escolha se quer ignorar os mods só de cliente. O app usa os JARs locais ou consulta o Modrinth pelo SHA-1, lista itens sem correspondência, verifica os arquivos e cria um backup. As versões divergentes permanecem como estão.
- **Downloads** — acompanhe tamanho, velocidade e progresso das transferências da sessão. Repita um download com falha diretamente pelo painel.

### Missões e traduções

Descreva o tema e o ritmo da progressão no chat. Depois, abra **Missões** para explorar os capítulos e as dependências na árvore interativa.

- **Odyssey Quests (Heracles)** — instalação automática em packs de Minecraft 1.20.1.
- **FTB Quests (SNBT)** — criação de capítulos e missões para Minecraft 1.20.x e 1.21.x, com validação dos itens e das entidades existentes nos mods do pack.
- **Edição visual** — selecione um nó e clique em **Mudar missão…** para editar título, subtítulo, descrição e ícone. No FTB, ajuste também o tamanho exibido no mapa. Arraste os nós e escolha **Salvar posições** ou **Descartar posições**. O app faz backup ao salvar e trata coordenadas inválidas nos dois formatos.
- **Traduzir missões para PT-BR** — confira a contagem, escolha o capítulo ou o livro inteiro e acompanhe o progresso. É possível cancelar e manter os textos originais. O app confere códigos e marcadores em cada lote e só grava depois de concluir a tradução e criar um backup.
- **Destino da tradução** — no FTB com arquivos de idioma, a tradução vai para `pt_br`, inclusive quando há um arquivo por capítulo. No FTB com textos embutidos e no Heracles, a tradução altera os arquivos de missão.

### Migrar e compartilhar

- **Portar modpack para outra versão** — identifica os mods instalados por hash no Modrinth, mostra o que tem versão nova e o que ficou de fora, e monta o perfil portado preservando mundos e configs.
- **Exportar `.mrpack`** — empacota seu perfil no formato oficial do Modrinth com manifest, overrides, configs e missões.
- **Montar pacote de servidor** — separa automaticamente mods exclusivos de cliente (shaders, minimapa, HUD) para gerar uma pasta pronta de servidor.
- **Compartilhar mundo singleplayer** — prepara um `.zip` para enviar a amigos, separando o inventário/personagem do dono para `playerdata/<uuid>.dat`, ignorando arquivos de lock e incluindo um guia passo a passo (`COMO USAR - LEIA PRIMEIRO.txt`).

![Migração e compartilhamento de um pack](assets/screenshots/port.png)

### Servidores

Crie um servidor dedicado a partir de um pack instalado, de um projeto do Modrinth, de um `.mrpack` ou do zero. No modo direto, o Packpilot baixa o Java adequado e evita que o computador entre em suspensão durante a partida. Também é possível usar **Docker**.

O painel reúne o console ao vivo, comandos rápidos, jogadores e a edição de `server.properties`. Configure a inicialização com o sistema e o reinício automático após uma queda.

- **Sincronizar clientes** — em servidores Fabric, Forge e NeoForge, compare os JARs ativos por identificador, nome e hash. Mods exclusivos do cliente são opcionais. O `.mrpack` usa `mods/`, `config/`, `defaultconfigs/` e `kubejs/`. Os mods identificados usam links do Modrinth e os demais vão em `overrides/`. O filtro ignora arquivos privados conhecidos e configurações com indícios de credenciais. Revise o conteúdo antes de enviar, especialmente scripts personalizados.
- **Perfil da JVM** — em **Configurações do servidor**, escolha G1GC, Aikar ou ZGC geracional e reinicie. O Aikar ajusta os parâmetros a partir de 12 GB. O ZGC geracional requer Java 21 ou superior. Em versões anteriores, o Packpilot usa G1GC e avisa no console. Vale para Java local e Docker.
- **Pré-geração de chunks** — instale o Chunky com o servidor desligado. Depois de ligar, escolha um raio de 500 a 5.000 blocos e inicie, pause, continue ou cancele a geração. Acompanhe o progresso no console.
- **Paper e Purpur** — crie um servidor do zero em modo direto ou Docker. Peça a instalação de plugins pelo chat ou use o painel. Em **Plugins**, busque no Modrinth ou Hangar, escolha uma versão compatível e clique em **Instalar**. O Packpilot confere o hash e analisa o JAR. Instale apenas plugins de confiança e reinicie para aplicar as mudanças.
- **Backups** — faça uma cópia agora, ao desligar ou a cada 30 minutos, 1, 3 ou 6 horas com o servidor online no Packpilot. Escolha quantas cópias manter. O padrão é oito em `.packpilot-server-backups/`. O ZIP inclui o mundo de `level-name`, Nether e End separados quando existirem, propriedades, whitelist, operadores e banidos. Desligue o servidor para restaurar. O app cria outra cópia antes de substituir os arquivos.
- **Atualizar modpack do servidor** — com o servidor desligado, selecione uma pasta de cliente ou um `.mrpack`. Revise os mods que entram, mudam, saem ou ficam de fora. A atualização preserva o mundo e as listas administrativas. Guarde à parte suas personalizações de `mods/`, `config/`, `defaultconfigs/`, `kubejs/`, `scripts/` e `server-overrides/`. Essas pastas são substituídas e ficam fora do backup do mundo.
- **Jogadores e desempenho** — gerencie whitelist, permissões de OP e banimentos. Acompanhe o tempo ligado e use **Medir TPS** para ver os ticks por segundo e o tempo por tick (MSPT) quando o servidor fornecer esses dados. No modo direto, acompanhe também a RAM e a CPU do Java.

![Painel de administração do servidor](assets/screenshots/server.png)

### Conexão e portas

Para jogar em um mundo singleplayer, instale o **e4mc** pelo Packpilot e abra o mundo para LAN pela internet. Para um servidor dedicado, consulte **Conexão e portas**.

- **Rede local** — o diagnóstico identifica o adaptador do gateway padrão e diferencia interfaces de VPN e WSL. Se necessário, repete a descoberta UPnP nas interfaces IPv4 ativas.
- **UPnP e CGNAT** — consulta o estado e o endereço externo do roteador, compara o resultado com o IP público e permite solicitar a abertura da porta. O painel reconhece conflitos com regras já existentes, como o erro SOAP `718`.
- **Firewall do Windows** — confira as regras do perfil de rede atual, inclusive as de Java e Docker, antes de liberar a porta.
- **Teste externo** — confira se o servidor está ouvindo localmente e acione o teste manual por serviços externos de status do Minecraft.
- **IPv6 e alternativas** — se o IPv4 estiver atrás de CGNAT, confira o IPv6 público detectado e as regras de entrada. Amigos com IPv6 podem tentar `[IPv6]:porta`. O app orienta a instalação do túnel Playit. Outra opção é usar uma rede privada com Tailscale ou ZeroTier.
- **Histórico** — as últimas dez verificações ficam em `net_history.json`, incluindo endereços, porta, NAT, UPnP, firewall e resultados dos testes. O log técnico em `logs/rede.log` registra interface, respostas SSDP, endereço de `rootDesc` e códigos HTTP e SOAP.

## IAs suportadas

A tradução usa a mesma IA configurada para o chat, via API ou CLI. Os textos das missões são enviados ao provedor escolhido. A memória global fica em `player_memory.json` na pasta de dados do aplicativo e, quando preenchida, acompanha os pedidos do chat.

Escolha o provedor e o modelo no seletor do chat ou em **Configurações**.

| Modo | Provedores | Como funciona |
| :--- | :--- | :--- |
| **CLI com sua conta** | **Gemini / Antigravity (`agy`)**, **Claude (`claude`)**, **ChatGPT (`codex`)**, **OpenCode (`opencode`)** | Usa a autenticação da sua própria assinatura/conta local, com descoberta automática dos modelos disponíveis e seletor de nível de esforço (*effort*). |
| **API / Modelos locais** | **OpenAI**, **Anthropic**, **OpenRouter**, **Gemini API**, **Ollama**, **LM Studio** ou qualquer endpoint compatível | Informe sua chave ou URL local e escolha o modelo que preferir. |

> **Chaves de API** ficam protegidas pelo DPAPI no Windows, pelas Chaves do macOS ou pelo Secret Service no Linux. Ao salvar, o Packpilot migra as chaves antigas. Se o cofre estiver indisponível, as alterações ficam só na sessão e o arquivo anterior é preservado. Abra Configurações para conferir o aviso. Referências de outro sistema não funcionam como chaves.

O seletor rápido e as configurações detectam modelos locais do **Ollama** e do **LM Studio**. Use **Atualizar** depois de baixar ou carregar outro modelo.

![Escolha de provedor, modelo e esforço da IA](assets/screenshots/ai-picker.png)

## Atalhos e preferências

Use **Ctrl** no Windows e no Linux ou **Cmd** no macOS. Os atalhos de navegação funcionam fora dos campos de texto.

| Atalho | Ação |
| --- | --- |
| **Ctrl+K** ou **Comandos** | Abrir a paleta de comandos |
| **Ctrl+N** | Iniciar uma conversa |
| **Ctrl+1** até **Ctrl+8** | Abrir uma página na ordem do menu |
| **Ctrl+,** | Abrir as configurações |
| **Ctrl +**, **Ctrl −** e **Ctrl 0** | Aumentar, diminuir ou restaurar a escala de 100% |

A paleta aceita buscas sem acentos por páginas, diagnósticos, modpacks, conversas e servidores. Navegue com ↑ e ↓, confirme com **Enter** e feche com **Esc**. Você também pode criar um modpack, abrir coleções, escolher a IA ou mudar o tema e o idioma.

- **Idioma / Language** — escolha português do Brasil, inglês ou detecção automática. A interface muda na hora e a próxima resposta da IA segue o idioma selecionado.
- **Aparência** — ajuste a escala de 90% a 125% e use os temas claro ou escuro. **Alto contraste** reforça as bordas e os contrastes de texto, inclusive em avisos, mapas e missões.
- **Cache e desempenho** — consulte o espaço usado por ícones e metadados, defina um limite de 64 MB a 1 GB ou use **Limpar cache** aqui ou pela paleta. O app remove primeiro os dados menos usados ao iniciar e preserva configurações, conversas e backups.
- **Packs grandes** — o cache `jar_meta_cache.json` reaproveita os dados de `fabric.mod.json`, `mods.toml` e `neoforge.mods.toml` quando caminho, tamanho e data de modificação permanecem iguais. O histórico, as comparações, as atualizações e o console desenham apenas as linhas visíveis. O console mantém até 3.000 linhas e oferece **Copiar log**.

## Atualizações e suporte

**Atualizar o Packpilot** — leia a prévia das notas no aviso e escolha **Atualizar agora (SHA-256)** ou abra **Configurações → Verificar atualizações**. Para escolher outra edição disponível no GitHub, use **Instalar outra versão / Rebaixar** e confirme a versão e o destino. É possível cancelar o download. O app bloqueia a instalação se o SHA-256 faltar ou divergir.

As edições portáteis do Windows e Linux podem reiniciar automaticamente quando a pasta permite substituir o arquivo. No macOS, abra o pacote verificado e substitua o aplicativo pelo Finder. Para instalações gerenciadas pelo sistema, siga as instruções de instalação manual.

**Exportar pacote de suporte (.zip)** — use **Diagnóstico**, **Configurações** ou **Ctrl+K** para gerar um arquivo local com dados do sistema, cache, perfis, contagens de mods, histórico de rede filtrado e trechos de logs com dados sensíveis ocultados. Conversas, anexos, mundos, saves e credenciais ficam de fora. Revise o ZIP antes de compartilhá-lo. O envio fica a seu critério.

## Como compilar

Instale o [Rust](https://rustup.rs/) e execute na raiz do repositório.

```bash
cargo test --locked
cargo build --release --locked
cargo run --release --locked
```

O executável fica em `target/release/`. Consulte o [guia de arquitetura](docs/ARCHITECTURE.md) para localizar as telas, as integrações com launchers e o código de recuperação de arquivos.

O Packpilot usa Rust, `eframe`, `egui` e `wgpu`, com sincronização vertical e renderização via DirectX 12 no Windows, Metal no macOS e Vulkan no Linux. A interface, os launchers e as missões têm módulos próprios. Configurações e conversas usam gravação atômica. Para scripts, as variáveis `PACKPILOT_*` têm prioridade sobre os nomes compatíveis `MBL_*`.

A integração contínua verifica o projeto no Windows, macOS e Linux. Os testes cobrem arquivos malformados, migração de dados, restauração de backups e instalação em perfil temporário do Prism. O [roteiro de validação](docs/RELEASE_CANDIDATE.md) descreve as verificações visuais de nove telas, do guia inicial, da paleta e do aviso de atualização, com 48 combinações de tamanho, escala, idioma e aparência.
