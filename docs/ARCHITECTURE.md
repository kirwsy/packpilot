# Arquitetura do Packpilot

O pacote Rust gera um executável. [main.rs](../src/main.rs) inicia a janela ou executa comandos de diagnóstico como `--tool`, `--ask` e `--serve`. Os módulos abaixo ficam em [src/](../src/).

## Interface e tarefas em segundo plano

[app.rs](../src/app.rs) mantém o estado de `App`, coordena as telas do egui e recebe resultados em `poll`. Tarefas de rede e do agente podem rodar em threads separadas e enviar eventos por canais. Para verificações ligadas a um perfil, `PackTask` descarta resultados se a pasta selecionada mudou.

Em [app/](../src/app/), `theme` reúne paleta, fontes e componentes. As telas de configuração, migração e missões ficam em `settings_page`, `port_page` e `quests_page`. O seletor de IA fica em `ai_picker`. As prévias, fotos e imagens do chat ficam em `modpack_card`. Os diálogos de confirmação ficam em `dialogs`.

## Minecraft e missões

[minecraft.rs](../src/minecraft.rs) reexporta as operações dos launchers. Em [minecraft/](../src/minecraft/), `detect` identifica instalações oficiais, Prism, Modrinth App e CurseForge e elimina duplicatas. `loaders` cria perfis isolados e instala carregadores. `launch` abre o launcher e verifica processos. `ram` calcula recomendações e grava a configuração no formato de cada launcher. Para excluir um pack, a interface consulta `survey_delete_modpack` antes da confirmação. `delete_modpack` verifica o destino novamente.

[quests.rs](../src/quests.rs) mantém a API comum. Em [quests/](../src/quests/), `registry` lê os registros dos JARs, `heracles` trata JSON e `ftb` trata SNBT e arquivos de idioma das versões 20 e 21. `viewer` monta a árvore compartilhada e oferece operações de leitura e edição. `edit` e `translate` concentram edição e tradução.

## Segurança das alterações

[backup/staging.rs](../src/backup/staging.rs) oferece bloqueio por perfil e prepara arquivos no mesmo sistema de arquivos do destino. Durante a aplicação, `Stage` guarda os originais antes de instalar os novos arquivos. Em caso de erro, desfaz as mudanças em ordem inversa. Se a restauração falhar, preserva a pasta de recuperação e informa o caminho.

## IA e servidores

[agent.rs](../src/agent.rs) coordena as chamadas ao modelo, envia eventos à interface e devolve os resultados de [tools.rs](../src/tools.rs) ao modelo. `ai` integra APIs e `cli` executa provedores em modo não interativo com o protocolo JSON `modbot_tool`.

[server.rs](../src/server.rs) monta uma pasta de servidor e filtra mods exclusivos do cliente. [hosting.rs](../src/hosting.rs) gerencia servidores locais com Java ou Docker, incluindo início, parada, console e reinício.

## Compatibilidade

[environment.rs](../src/environment.rs) consulta `PACKPILOT_<SUFIXO>` primeiro e aceita `MBL_<SUFIXO>` como alternativa. Os perfis e backups continuam usando `modbot-profiles/` e `.modbot-backup`. Os manifestos de missões continuam em `.modbot-quests.json` e `.modbot-ftbquests.json`.
