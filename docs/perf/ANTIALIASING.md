# Anti-aliasing: fios e bordas lisos à distância

Medido numa RX 6700 XT, 1080p, rota 1 do benchmark (ver `benchmarks/baseline.md`).

## Por que os fios serrilham

Fios, grades e antenas ficam mais finos que um pixel à distância. Com o upscaler em `balanced`, o jogo
renderiza em ~1129x635 e o FSR reconstrói 1080p: o fio some num quadro e volta no outro, e isso aparece
como serrilhado e cintilação. Quanto mais pixels renderizados, mais estável o fio.

## O que fazer, do mais barato ao mais caro

| Ajuste | Onde | Custo medido | Efeito |
|---|---|---|---|
| Manter o TAA do jogo junto com o FSR | `options.ini`: `game_taa = keep` (já está) | ~0 (T2) | O launcher já recomenda isso para linhas finas |
| Filtragem anisotrópica 16x | `launcher.ini`: `advanced = ...;ANISOTROPY=16` | não medido, costuma ser 1–2% | Ruas e texturas inclinadas nítidas até longe (não afeta a borda de geometria) |
| Nitidez baixa ou desligada | `upscaler_sharpening = off` ou `0.2` | ~0 | Nitidez alta faz fio fino "andar" e piscar |
| FSR 3.1 em `quality` | `settings.ini`: `upscaler_mode = quality` | 27,5 FPS (T6), igual à referência antiga | Render 1280x720: fios mais contínuos que no balanced |
| FSR 3.1 em `native` (FSR como anti-aliasing puro) | `upscaler_mode = native` | 26,2 FPS (T5), ~10% abaixo do balanced | O mais liso sem perder resolução |
| Super-resolução virtual da AMD (VSR) | Adrenalin > Tela > VSR, jogo em 2560x1440 | alto (saída 1,8x maior) | Muito liso, mas tira 30 FPS de alcance |

## Observações

- O FSR 4 reconstrói fios finos melhor que o FSR 3.1 no mesmo modo, mas na RX 6700 XT ele custa ~2 ms
  fixos por quadro (T4). Vale comparar a olho: apagar `FSR_VERSION=3.1` do `launcher.ini` volta ao FSR 4.
- Viés de mip negativo (`LARP_MIP_BIAS`) deixa texturas mais nítidas sob upscaling, mas pode piorar a
  cintilação. Não é a ferramenta para fios.
- Não use o "Radeon Image Sharpening" do driver junto com a nitidez do FSR.

## Configuração deixada no PC (2026-12-15)

- `settings.ini`: FSR, `upscaler_mode = quality`.
- `launcher.ini`: `advanced = FSR_VERSION=3.1;ANISOTROPY=16`.
- `options.ini`: `game_taa = keep`.
