# Traduções (locales)

Tudo o que o larp-amd mostra na tela vem de arquivos JSON nesta pasta. Para traduzir ou corrigir
um texto, basta editar o arquivo do idioma: não é preciso mexer em código.

| Arquivo | O que traduz | Formato |
|---|---|---|
| `locales/<idioma>.json` (ex.: `pt-BR.json`) | O jogo: menu F10, painel F9, avisos, barra de compilação dos shaders, benchmark | chave → texto |
| `locales/launcher/<idioma>.json` (ex.: `launcher/pt-BR.json`) | O launcher (`launcher.cmd`): páginas, botões, opções, mensagens | frase em inglês → tradução |

Os dois arquivos têm a mesma forma (parecida com a do i18next):

```json
{
    "tag": "pt-BR",
    "name": "Português (Brasil)",
    "aliases": ["pt"],
    "messages": {
        "...": "..."
    }
}
```

`tag` é o código do idioma, `aliases` são outros códigos que também levam a este arquivo (um
Windows em `pt-PT` cai em `pt` e usa este), e `messages` são as traduções.

## Qual idioma aparece

1. Se você escolheu um idioma (opção **Idioma** na página **Tela** do launcher, ou no F10 do
   jogo), vale essa escolha. Ela fica gravada como `language = pt-BR` em
   `data\7952987A\settings.ini`.
2. Senão (ou com a escolha **sistema**), vale o idioma de exibição do Windows.
3. Se não houver arquivo para esse idioma, fica tudo em inglês.

O launcher lê o idioma quando abre: depois de trocar, feche e abra o launcher de novo. O jogo
troca na hora.

## Jogo: `locales/<idioma>.json`

Cada linha é `"chave": "texto"`. A chave nunca muda; só o texto à direita é traduzido.

```json
"menu.choice.on": "ativado",
"bench.note.recorded": "Rota gravada: {0} s, salva em {1}.",
```

- `{0}`, `{1}`... são lugares onde o programa coloca um número, um nome ou um caminho. Mantenha
  os mesmos `{n}` do inglês (a ordem pode mudar).
- Todo idioma precisa ter todas as chaves do `en.json` (um teste confere). Uma chave nova entra
  em todos os arquivos; onde ainda não houver tradução, ela fica com o texto em inglês.
- Mantenha as chaves em ordem alfabética.
- No menu F10, os nomes das opções têm cerca de 31 caracteres de espaço antes da coluna do valor:
  prefira rótulos curtos.
- Estes arquivos entram no `larp.exe` quando ele é compilado: depois de editar, é preciso
  compilar de novo (`cargo build --release`) para ver a mudança no jogo.

## Launcher: `locales/launcher/<idioma>.json`

Aqui a chave é a própria frase em inglês, exatamente como aparece no launcher em inglês, e o
valor é a tradução:

```json
"Check for updates": "Procurar atualizações",
"Route {0}": "Rota {0}",
"Release {0} is out (you have {1}).\nDownload it ({2} MB) and update this folder?...": "A versão {0} foi lançada (você tem a {1}).\nBaixar..."
```

- A frase em inglês precisa estar igual à do launcher, letra por letra (maiúsculas, pontuação,
  espaços). Se não bater, o texto simplesmente continua em inglês.
- `{0}`, `{1}`... funcionam como no jogo: na frase em inglês, marcam a parte que muda (um número,
  um nome, um caminho); na tradução, dizem onde essa parte entra.
- `\n` é uma quebra de linha.
- Uma frase que não está no arquivo aparece em inglês. Para achar o inglês exato, veja
  `launcher/windows/launcher2.ps1` (os textos da janela) e `launcher/windows/launcher-options.json`
  (os campos `l` = nome da opção, `a` = descrição, `names` = nome mostrado de um valor, e os nomes
  das páginas e seções).
- Os **valores** das opções (`low`, `high`, `on`, `off`, `auto`, `quality`, `performance`,
  `fsr`, `dlss`...) são gravados assim nos arquivos de configuração e o launcher os mostra como
  estão, em inglês, de propósito. (No menu F10 do jogo, `on`/`off`/`low`/`medium`/`high` já
  vinham traduzidos pelas chaves `menu.choice.*`; os modos do upscaler ficam em inglês.)
- Este arquivo não precisa de compilação: basta copiá-lo para o pacote (veja abaixo).

## Colocar o launcher traduzido no pacote

O pacote de release (a pasta com `launcher.cmd`) traz o launcher em inglês. Para usar o deste
repositório com as traduções:

```powershell
powershell -ExecutionPolicy Bypass -File launcher\windows\install.ps1 -Package F:\larp-run
```

Ele copia `launcher2.ps1`, `launcher-options.json` e `locales\launcher\*.json` para
`<pacote>\bin\` (os arquivos originais ficam guardados como `*.before-translation`). O botão
**Procurar atualizações** do launcher instala o launcher em inglês da nova versão: rode o
`install.ps1` de novo depois de atualizar.

## Um idioma novo

1. Copie `locales/en.json` para `locales/<código>.json`, troque `tag`, `name` e `aliases` e
   traduza os textos. Inclua o código na lista de idiomas da opção `language`
   (`crates/larp-game/src/settings.rs` e `LANG_TAGS` em `crates/larp-hle/src/settings.rs`) e
   ajuste a contagem de idiomas no teste de `crates/larp-core/src/i18n.rs`.
2. Para o launcher, copie `locales/launcher/pt-BR.json` para `locales/launcher/<código>.json`,
   troque `tag`, `name` e `aliases` e reescreva os valores (o lado direito).

## O que continua em inglês

- No launcher, os valores de configurações gravados nos arquivos (`options.ini`, `settings.ini`,
  `controls.ini`); em todo lugar, termos técnicos como FSR, DLSS, XeSS, Reflex, Anti-Lag, V-Sync, HDR.
- Os logs (`logs\*.log`), as informações do sistema copiadas para relatos e as mensagens de linha
  de comando do `larp.exe`: são lidos por quem mantém o projeto.
- Os scripts que rodam sem janela (`launch2.ps1`, `update.ps1`, `configure.ps1`).
