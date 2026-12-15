# Baseline e testes de uma variável

| Campo | Valor |
|---|---|
| Data | 2026-12-15 |
| Release / commit | 2e7ccb3 (claude/project-thread-fgdtjj), pacote F:\larp-run |
| Hardware | Ryzen 7 5800X, RX 6700 XT 12 GB, 32 GB DDR4, Windows 11 build 26300 |
| Driver AMD | 32.0.21045.29003 |
| Resolução / upscaler / modo | 1920x1080, FSR balanced, limite 60 fps, Anti-Lag 2 ligado, sem geração de quadros |
| Rota | route 1 do benchmark integrado (56,6 s por passada) |

## Protocolo

1. Fechar o launcher e editar `settings.ini`, `options.ini` e `launcher.ini` **antes** de abrir o launcher (ele regrava os três ao iniciar o jogo).
2. Launcher > Benchmark > Iniciar benchmark, 3 passadas, configuração "minhas".
3. Ler `data\benchmark\results.csv` e conferir em `logs\play.log` que a mudança foi aplicada.
4. Mudar uma variável por vez e voltar à referência antes do teste seguinte.

## Resultados

| Teste | Mudança | FPS médio por passada | Média | 1% low médio | Frametime mediano | Veredito |
|---|---|---|---|---|---|---|
| Referência | FSR 4.1.2 balanced | 28,45 / 27,21 | 27,8 | 16,0 | ~35,6 ms | referência |
| T1 | `sync_interval = 1` | 27,88 / 27,22 / 27,09 | 27,4 | 16,8 | ~36,1 ms | sem ganho, revertido |
| T2 | `game_taa = auto` | 28,16 / 26,83 / 26,93 | 27,3 | 16,5 | ~36,2 ms | sem ganho, revertido |
| T3 | FSR performance (render 960x544) | 27,93 / 27,45 / 26,69 | 27,4 | 17,0 | ~36,3 ms | sem ganho: resolução não é o limite |
| T4 | FSR 3.1.6 no lugar do 4.1.2 (`advanced = FSR_VERSION=3.1`) | 28,19 / 29,75 / 29,40 | **29,1** | **18,5** | ~34,1 ms | **ganho: +5% médio, +15% no 1% low** |
| T5 | FSR 3.1 + `upscaler_mode = native` (render 1920x1080, FSR só como anti-aliasing) | 26,52 / 25,65 / 26,32 | 26,2 | 13,3 (uma passada com travada) | ~37,7 ms | imagem mais lisa, custa ~10% |
| T6 | FSR 3.1 + `upscaler_mode = quality` (render 1280x720) | 28,03 / 27,47 / 26,99 | 27,5 | 16,9 | ~36,0 ms | mesmo FPS da referência, imagem mais nítida |

A referência teve só 2 passadas válidas (a terceira foi perdida por um erro de contagem no launcher, já corrigido).

## Diagnóstico

- Baixar a resolução interna para 960x544 não mudou nada, então o jogo não está limitado por pixels.
- Na referência, a fila da GPU ficou ocupada 82–89% do tempo, a CPU gastou ~9–11 ms por quadro preparando 6–9 mil draws, e a placa usou 9,1 de 10,7 GB.
- O FSR 4 roda na RX 6700 XT (RDNA2) sem o hardware próprio que ele espera, como um custo fixo por quadro. Trocar para o FSR 3.1 tirou ~2 ms desse custo.
- O que sobra parece ser custo fixo da GPU (sombras RT, passes do jogo) ou sincronização CPU/GPU, não resolução.

## Próximos testes sugeridos

- Sombras RT dinâmicas desligadas (opção do jogo `rt_dynamic_shadows`).
- `gpu_debug = off` (desliga o DRED, `LARP_D3D12_DRED`).
- `LARP_EVEN_PACING`.
- Repetir sempre por cima do T4 (FSR 3.1) se ele virar a nova referência.
- Com o FSR 3.1 a resolução interna volta a pesar (T4 a T6): o custo fixo era do FSR 4.

## Observações do ambiente

- Limite de memória do Windows (RAM + page file) era 37,9 GB; o jogo usa ~40 GB. A primeira tentativa caiu por "paging file too small". Há um page file pendente no G: que só vale depois de reiniciar o Windows.
- O F: (onde ficam o pacote e o cache de shaders) tem só ~5 GB livres.
