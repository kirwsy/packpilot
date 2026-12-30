# Packpilot v0.9.9 — Release Candidate

O escopo funcional da v1.0.0 está congelado. Até o lançamento, entram correções de regressões, compatibilidade, segurança e documentação.

## Validação da 0.9.9

- [x] Windows x64, compilação de release e testes com avisos tratados como erros. Passaram 214 testes, com três integrações ignoradas.
- [x] Recuperação de trocas interrompidas, conflito com edição posterior, diário inválido e reimportação em perfil temporário do Prism.
- [x] Teste do conteúdo renderizado do diagnóstico em português e inglês, incluindo versão instalada, exigida e mod responsável.
- [x] As 12 capturas nativas passaram na verificação de integridade no Windows.
- [ ] Confirmar os resultados nativos da nova versão no macOS e Linux e abrir o jogo com os launchers reais.

O diário cobre a troca dos arquivos do perfil. As mudanças externas do launcher, do loader e da RAM ficam fora da reversão. Após uma recuperação manual, os arquivos deslocados ficam na pasta de trabalho em `.packpilot-backups` para conferência.

## Verificações anteriores da 0.9.5

- [x] Windows x64 com avisos tratados como erros no `cargo check --all-targets`. A suíte teve 206 aprovações, nenhuma falha e três testes de integração ignorados. Os dez testes de stress passaram em 1,74 s na execução isolada.
- [x] Build de release e sete capturas nativas aprovadas pelo Windows PowerShell. A pasta temporária foi removida.

- [x] As nove telas usam a mesma rotina de desenho no aplicativo e na matriz headless do egui. Cada uma passa por 48 combinações de tema claro ou escuro, contraste normal ou alto, escala de 90%, 100% ou 125%, pt-BR ou inglês e janela de 900×620 ou 1360×800.
- [x] A matriz verifica limites dos painéis e janelas, recortes finitos, os três passos do guia, abertura e fechamento da paleta e navegação por teclado após o aviso de atualização simulado.
- [x] O corpus determinístico cobre SNBT e idiomas FTB, Heracles, metadados JAR, cache, configurações, shaders, diffs, logs, arquivos ZIP, somas SHA-256, URLs e remoção de dados pessoais.
- [x] As migrações cobrem instalação limpa, configurações esparsas da v0.1 à v0.8, chaves antigas e falha de cofre, prefixos de ambiente, conversas, memórias, coleções e restauração de snapshot com preservação do mundo e de configurações alheias ao backup.
- [x] Revisão dos caminhos específicos de Windows, macOS e Linux em atualização, cofres, monitor do sistema, detecção de launchers e cache. O suporte, a limpeza de cache e o guia usam código compartilhado.
- [ ] Confirmar a compilação e os testes nativos de macOS e Linux na matriz de CI. A validação local desta RC foi feita no Windows.

## Como reproduzir

Na raiz do aplicativo, use Rust estável. No PowerShell, defina `$env:RUSTFLAGS = '-D warnings'`. Em um shell POSIX, use `export RUSTFLAGS='-D warnings'`.

```sh
cargo check --all-targets
cargo test
cargo test rc_visual_matrix
cargo test rc_stress
cargo test rc_migration
cargo build --release
```

Os filtros permitem repetir partes da suíte. O gerador xorshift64 usa semente fixa e não depende de uma rede, credenciais ou arquivos de jogo. Os testes de integração marcados com `#[ignore]` ficam fora da execução padrão.

## Capturas nativas

Use uma sessão gráfica com espaço para 1360×800, escala de tela de 100%, Python 3 e Pillow. Instale Pillow no interpretador do ambiente com `python -m pip install Pillow` ou `python3 -m pip install Pillow`. Execute o comando do seu sistema após o build.

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\visual_regression.ps1
```

```sh
sh scripts/visual_regression.sh
```

Os dois scripts chamam o mesmo verificador. Ele executa o binário de release com `--screenshot` e `--size=1360x800` para as nove telas, o guia e variações de aparência e idioma. O diagnóstico usa dois JARs sintéticos com um conflito de versões. Cada processo tem 90 segundos para terminar com código zero. O PNG deve ser decodificável, ter 1360×800 pixels, mais de 10 KiB, mais de 16 cores e variação de pelo menos 32 em um canal RGB. É uma verificação de integridade visual, sem comparação pixel a pixel com imagens de referência. Para guardar cópias, use `python scripts/visual_regression.py --output shots/rc099`.

O processo filho usa uma pasta temporária como diretório de trabalho. `PACKPILOT_DATA_DIR` seleciona a pasta de dados sem importar dados antigos. `PACKPILOT_MCDIR` aponta para o Minecraft sintético. Sem essas variáveis, os caminhos habituais continuam valendo. O prefixo antigo `MBL_` serve de alternativa.

Com `--screenshot`, `PACKPILOT_VISUAL_TEST=1` evita sondar CLIs, buscar dados da página inicial e misturar perfis reais nas capturas. O catálogo começa vazio. `PACKPILOT_VIEW` escolhe a tela, `PACKPILOT_THEME=light` ativa o tema claro, `PACKPILOT_HIGH_CONTRAST=1` aumenta o contraste e `PACKPILOT_ONBOARDING=1` exibe o guia. O verificador remove os dados e as imagens temporárias inclusive em caso de erro.

## Reservado para a v1.0.0

- [ ] Assinar os binários e concluir a notarização no macOS.
- [ ] Distribuir pelo winget, Homebrew e Flathub.
- [ ] Publicar o guia de contribuição.
- [ ] Publicar a página de apresentação e download.
