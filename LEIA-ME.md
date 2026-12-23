# Tela Extra 1.4.0

- `servidor/`: programa do Windows (Rust). Compilar: `cargo build --release --target x86_64-pc-windows-gnu`
- `android/`: aplicativo (Java, sem Gradle). Compilar: `android/compilar.sh`
- `instalador/`: script NSIS
- `chave/telaextra.jks`: chave que assina o APK (senha `telaextra`). Guarde: sem ela, uma versão nova não instala por cima da antiga. `chave/atualizacao.pem` assina as atualizações do Windows.
- `servidor/terceiros/winit`: biblioteca de janela com correção para monitores que somem.

Registro de erros no Windows: `C:\ProgramData\TelaExtra\registro.txt`

## Lançar uma versão
1. Descreva a versão no topo de `mudancas.json` (é a origem do histórico no Windows, no Android e na Release).
2. `python3 ferramentas/lancar.py 1.5.0` compila tudo e deixa os arquivos em `publicar/`.
3. No GitHub, em bruno-brigido/tela-extra, crie a Release com a tag `v1.5.0` e anexe os arquivos de `publicar/`.

A pasta `chave/` nunca vai para o GitHub: quem tiver esses arquivos consegue assinar atualizações falsas.
