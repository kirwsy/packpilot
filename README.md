<p align="center">
  <img src="assets/icon-128.png" width="84" height="84" alt="Packpilot" />
</p>

<h1 align="center">Packpilot</h1>

<p align="center">
  <strong>Gerencie mods, modpacks, shaders, texturas, missões e servidores de Minecraft usando a sua própria IA.</strong><br />
  Sem mensalidade de IA embutida, sem caçar arquivos manualmente e sem adivinhar versões.
</p>

<p align="center">
  <a href="https://github.com/kirwsy/packpilot/releases/latest"><strong>Baixar última versão (Windows e macOS)</strong></a>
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

O **Packpilot** é um aplicativo desktop nativo feito em Rust (`eframe`/`egui` + `wgpu`/DirectX 12) que transforma pedidos em linguagem natural em instalações prontas para jogar no Minecraft. Em vez de pagar por créditos de uma IA fechada ou ficar preso a modelos fracos, você conecta **a IA que já usa** — direto da sua conta via CLI, por chave de API ou rodando localmente.

---

## Funcionalidades

### 1. Chat inteligente para montar e ajustar seu Minecraft
Descreva o que você quer em português (ou inglês) e o Packpilot executa as etapas automaticamente:
- **Mods, modpacks, shaders e pacotes de textura** buscados no **Modrinth**, escolhendo a versão compatível com o seu Minecraft e baixando dependências obrigatórias automaticamente.
- **Instalação automática de loaders**: instala e cria perfis isolados de **Fabric**, **Forge** (1.13+) e **NeoForge** (1.20.2+) sem precisar baixar instaladores separados.
- **Ajuste de configurações e shaders por conversa**: peça para mudar opções de mods, arquivos de config ou configurações de shader sem precisar editar texto na mão (com backup antes de alterar).
- **Diagnóstico de crashes**: anexe ou arraste logs de crash (`latest.log`, `crash-reports`) direto para a janela do chat para a IA analisar o problema e propor ou aplicar a correção.
- **Modos dedicados**: alterne entre *Auto*, *Mods*, *Modpack*, *Pack personalizado*, *Shaders*, *Pacotes de textura*, *Configurações* e *Corrigir crash*.

<p align="center">
  <img src="assets/screenshots/ai-picker.png" alt="Seletor de provedor, modelo e esforço de IA" width="100%" />
</p>

### 2. Aba **Instalados** — gerenciamento com um clique
Detecta automaticamente suas instalações do **Launcher oficial do Minecraft**, **Prism Launcher**, **Modrinth App** e **CurseForge App** (ou qualquer pasta escolhida manualmente):
- **Ativar / desativar mods sem apagar** (alternando `.jar` ↔ `.jar.disabled`) e remover arquivos com confirmação. O que você ou a IA remove fica guardado por pelo menos 7 dias e volta com 1 clique.
- **Atualização em lote com 1 clique** via Modrinth, verificando versões compatíveis com o seu loader e pulando downgrades.
- **Saúde do modpack e FPS**: verifica duplicatas, dependências faltando, conflitos conhecidos e sugere melhorias de desempenho.
- **Pontos de restauração (backups)**: salva snapshots de mods e configs (até 8 por perfil, com backup automático antes de atualizar) para voltar atrás quando quiser.

<p align="center">
  <img src="assets/screenshots/installed.png" alt="Aba Instalados do Packpilot" width="100%" />
</p>

### 3. Aba **Missões** — criação e visualizador de Questlines
Crie progressões completas para o seu modpack apenas descrevendo o tema ou o ritmo que você quer:
- **Odyssey Quests (Heracles)** — suporte completo com instalação automática em packs 1.20.1.
- **FTB Quests (SNBT)** — gera capítulos e missões para 1.20.x e 1.21.x validando os itens e entidades reais dos mods instalados no seu pack.
- **Visualizador gráfico interativo**: navegue pela árvore de missões, capítulos e dependências visualmente dentro do próprio app.

### 4. Aba **Portar** — portar, exportar e compartilhar
- **Portar modpack para outra versão**: identifica os mods instalados por hash no Modrinth, mostra o que tem versão nova e o que ficou de fora, e monta o perfil portado preservando mundos e configs.
- **Exportar `.mrpack`**: empacota seu perfil no formato oficial do Modrinth com manifest, overrides, configs e missões.
- **Montar pacote de servidor**: separa automaticamente mods exclusivos de cliente (shaders, minimapa, HUD) para gerar uma pasta pronta de servidor.
- **Compartilhar mundo singleplayer**: prepara um `.zip` seguro para enviar a amigos, separando o inventário/personagem do dono para `playerdata/<uuid>.dat`, ignorando arquivos de lock e incluindo um guia passo a passo (`COMO USAR - LEIA PRIMEIRO.txt`).

<p align="center">
  <img src="assets/screenshots/port.png" alt="Aba Portar, Exportar e Compartilhar do Packpilot" width="100%" />
</p>

### 5. Aba **Servidor** — hospede no seu PC ou jogue sem servidor
- **Meus servidores**: crie servidores dedicados a partir de um modpack instalado, do Modrinth, de um `.mrpack` ou do zero — rodando **direto no computador** (baixa o Java certo automaticamente e impede o PC de dormir enquanto ligado) ou via **Docker**. Inclui console ao vivo, comandos rápidos, lista de jogadores, configurações de `server.properties`, auto-restart em caso de queda e início automático com o sistema.
- **Jogar sem servidor (LAN pela internet)**: instala o mod gratuito **e4mc** com um clique para abrir seu mundo singleplayer para amigos sem mexer no roteador.
- **Conexão e portas (diagnóstico completo de rede)**:
  - **UPnP inteligente**: identifica a placa de rede local do gateway padrão (evitando que VPNs como Tailscale, ZeroTier ou WSL sequestrem a descoberta) + Plano B que varre todas as placas IPv4 ativas da rede local.
  - **Detecção real de CGNAT**: consulta `GetStatusInfo` e `GetExternalIPAddress` no roteador e compara diretamente com o seu IP público.
  - **Abertura de porta e regras manuais**: abre a porta via UPnP e reconhece conflitos (como erro SOAP `718`) como regra manual já existente, sem acusar falso erro de UPnP.
  - **Firewall do Windows**: audita regras existentes (inclusive Docker e Java) para o perfil de rede atual e libera a porta em um clique.
  - **Teste de fora da rede**: verifica se o servidor está ouvindo localmente e consulta serviços externos de status do Minecraft para confirmar se amigos conseguem entrar.
  - **Playit integrado**: orienta e instala o túnel gratuito **Playit** quando a operadora usa CGNAT.
  - **Log técnico completo**: registra placa usada, respostas SSDP, URL do `rootDesc` e códigos HTTP/SOAP na interface e em `logs/rede.log`.

<p align="center">
  <img src="assets/screenshots/server.png" alt="Painel de servidor dedicado do Packpilot" width="100%" />
</p>

---

## IAs suportadas

Você escolhe o provedor e o modelo direto no seletor do chat ou em **Configurações**:

| Modo | Provedores | Como funciona |
| :--- | :--- | :--- |
| **CLI (sua conta, sem chave de API)** | **Gemini / Antigravity (`agy`)**, **Claude (`claude`)**, **ChatGPT (`codex`)**, **OpenCode (`opencode`)** | Usa a autenticação da sua própria assinatura/conta local, com descoberta automática dos modelos disponíveis e seletor de nível de esforço (*effort*). |
| **API / Modelos locais** | **OpenAI**, **Anthropic**, **OpenRouter**, **Gemini API**, **Ollama**, **LM Studio** ou qualquer endpoint compatível | Informe sua chave ou URL local e escolha o modelo que preferir. |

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

## Novidades da versão 0.2.1

- **Chat do modpack dentro da aba Instalados**: converse com a sua IA sobre o modpack selecionado sem sair da aba — a IA já conhece a pasta, a versão, o loader e os mods instalados.
- **Visual novo, estilo painel**: menu na lateral esquerda (páginas, conversas recentes, suas instâncias do Minecraft e a IA em uso), início com números rápidos (instâncias, mods, conversas, memória) e, em telas largas, um Monitor ao vivo de processador e memória com dicas.
- **Início mais limpa e fonte nova**: IBM Plex Sans no app inteiro, números no formato brasileiro, título fixo e só o bloco de grama com a sua instância no destaque.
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
1. Acesse a página de [**Releases**](https://github.com/kirwsy/packpilot/releases/latest) e baixe **`Packpilot-v0.2.1-windows-x64.exe`** (ou o `.zip`).
2. Abra o executável diretamente — não precisa instalar.

### macOS (Apple Silicon M1–M4 e Intel)
1. Acesse a página de [**Releases**](https://github.com/kirwsy/packpilot/releases/latest) e baixe **`Packpilot-v0.2.1-macos-universal.dmg`** (ou o `.zip`).
2. Abra o `.dmg` e arraste o **Packpilot.app** para a pasta **Aplicativos** (*Applications*).
3. Na primeira vez que abrir, se o macOS avisar sobre desenvolvedor não identificado, clique com o botão direito em **Packpilot.app** → **Abrir** → **Abrir** (ou em *Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim*).

### Primeiros passos
- Clique no seletor de IA no canto inferior direito do chat (ou em **Configurações**) para conectar sua IA preferida.
- Se um modpack fechar ao abrir: vá em **Instalados → Saúde e FPS → Completar sozinho**, ou peça no chat "meu modpack está crashando".
- Digite o que deseja instalar ou abra as abas **Instalados**, **Portar**, **Servidor** ou **Missões**.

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
