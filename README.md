# Packpilot

Desktop app em Rust (`eframe`/`egui` + `wgpu`) para gerenciar mods, modpacks, shaders, pacotes de textura, missões e servidores de Minecraft usando **sua própria IA** (via CLI — Gemini/Antigravity, Claude, ChatGPT/Codex, OpenCode — ou chave de API / modelos locais).

## Principais recursos

- **Chat com sua própria IA**: peça mods, modpacks, shaders, texturas, ajustes de configuração ou diagnóstico de crashes sem depender de planos pagos embutidos.
- **Instalação automática de loaders**: instala e configura **Fabric**, **Forge** e **NeoForge** automaticamente na pasta correta do perfil.
- **Gerenciamento de mods (Instalados)**: detecta perfis do Launcher oficial, Prism Launcher, Modrinth App e CurseForge App; ativa/desativa mods sem apagar, atualiza com um clique pelo Modrinth, verifica saúde/dependências e cria backups automáticos.
- **Missões (Quests)**: gera e visualiza árvores de missões para **Odyssey Quests (Heracles)** e **FTB Quests (SNBT)**.
- **Portar, Exportar e Compartilhar**: porta modpacks para novas versões, exporta `.mrpack`, monta pacote de servidor e compartilha mundos singleplayer com segurança.
- **Servidor dedicado e rede**: cria e gerencia servidores nativos ou via Docker, inclui diagnóstico completo de rede (UPnP com seleção correta de interface LAN + Plano B multi-interface, detecção de CGNAT, firewall do Windows, teste externo e integração com Playit/e4mc).

## Como compilar e executar

Requisitos: [Rust](https://rustup.rs/) (edition 2021).

```bash
cargo build --release
cargo run --release
```

Para rodar os testes automatizados:

```bash
cargo test
```
