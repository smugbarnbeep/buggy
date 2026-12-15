# Auditoria de desempenho — larp-amd

Branch: `claude/perf-graphics-fps` (a partir de `claude/project-thread-fgdtjj`, commit `2e7ccb3`).
Base: [PERF_GUIDE.md](PERF_GUIDE.md). Auditoria só de leitura: nenhum código foi alterado.

Alvo: Ryzen 7 5800X, RX 6700 XT 12 GB (RDNA 2), 32 GB DDR4, Windows 11.
Relato inicial: 20–24 FPS, **medido por acesso remoto**. Meta: 30 FPS reais estáveis, depois 40.

## 1. Conclusão curta

O repositório já tem quase toda a instrumentação que o guia pede (benchmark com rota fixa,
painel F9 com 1% e 0,1% low, CSV de frametimes, amostrador de CPU/GPU/VRAM, relatório de
travadas). Também já expõe dezenas de opções gráficas do jogo no launcher. O que **falta** é:

1. Uma medição de referência feita no PC, sem acesso remoto, com o benchmark que já existe.
2. Perfis prontos (Desempenho / Equilibrado / Qualidade) que preencham essas opções de uma vez.
3. Um diagnóstico de onde está o gargalo (CPU da camada de tradução, GPU ou esperas).

Não há como saber, sem medir, se 20–24 FPS é limite de GPU ou de CPU. Numa camada de
compatibilidade como esta, o custo de CPU (tradução de comandos, cópias de memória do título,
submissões) costuma pesar mais do que a resolução. Se for o caso, baixar gráficos rende pouco.

## 2. Onde fica cada coisa no código

| Área | Onde | O que já existe |
|---|---|---|
| Shader cache (tradução) | `crates/larp-gpu/src/shader_cache.rs`, `shader_manifest.rs`, `crates/larp-pipeline/src/cache.rs` | Cache em disco por conteúdo + versão do tradutor (BLAKE3), escrita atômica, invalidação correta |
| Pipelines D3D12 | `crates/larp-gpu/src/pipeline/` (`make.rs`, `blobs.rs`, `created.rs`, `manifest.rs`) | Blobs compilados em disco, lista `drawn-pipelines.txt`, famílias de pipeline, espera por frame |
| Espera de pipeline em jogo | `LARP_PIPELINE_WAIT_MS`, `pipeline_hold` (`all`/`drawn`) | Opção "Pipeline wait" (8/4 ms) e "Load all shaders before the start" |
| Upscaler FSR | `crates/larp-gpu/src/fsr.rs`, `ffx.rs`, `dlss.rs`, `xess.rs`, `sharpen.rs`, `mip_bias.rs` | FSR 3.1 / FSR 4 no lugar do upscaler do jogo; modos native…ultra performance; nitidez |
| Geração de quadros | `fsrfg.rs`, `xefg.rs`, `dlssfg.rs`, `framewarp.rs`, `fgcar/`, `hudless.rs` | XeSS FG padrão, FSR FG (3.1/4.0), proxy da swap chain AMD, correções de carro/bordas |
| Latência | `antilag.rs` (Anti-Lag 2), `reflex.rs` | Anti-Lag 2 recomendado em AMD |
| Frame pacing | `crates/larp-gpu/src/frame.rs`, `LARP_EVEN_PACING` | Pacing uniforme existe mas é opt-in e **não foi medido** ("not yet measured here") |
| Sincronização CPU/GPU | `fence.rs`, `queue.rs`, `queues.rs`, `submitahead.rs`, `barriers.rs`, `framewaits.rs` | `LARP_SUBMIT_AHEAD` (opt-in), `LARP_CARD_TIMES` mostra onde o quadro espera |
| Otimizações de CPU | `perf_flags.rs` | Várias flags ligadas por padrão, desligáveis para teste A/B |
| VRAM / streaming | `memory.rs`, `hostmem.rs`, `residency.rs`, `vramtrace.rs`, `stream_budget`, `LARP_STREAM_AUTO` | Orçamento de streaming, prioridades de residência, rastreio de VRAM |
| Travadas | `hitch.rs`, `stall.rs` | Todo quadro longo é logado com a causa (pipeline, cópia, submit, present) |
| Overlay de FPS | `crates/larp-gpu/src/overlay/perf.rs` | F9: FPS real e FPS gerado separados, frametime, 1%/0,1% low, uso da GPU, VRAM, pipelines |
| Frametimes em CSV | `frametimes.rs` (`RUST_FRAME_TIMES=<arquivo>`), `frametimes_summary.py` | CSV por quadro e resumo com `--skip` |
| Amostragem externa | `profile_sampler.ps1` | CPU por thread, memória, motores da GPU, VRAM |
| Benchmark | `crates/larp-hle/src/modules/gameinput/bench.rs`, aba Benchmark do launcher | Gravação de rota de câmera (F11) e reprodução idêntica a cada execução, com gráfico e histórico |
| Opções gráficas | `crates/larp-game/src/settings.rs`, `crates/larp-hle/src/settings*`, `launcher/windows/launcher-options.json` | ~100 opções do jogo (sombras, reflexos, volumetria, água, distâncias, RT, população via LOD) |
| Threads | opções `cpu_cores`, `defer_lists`, `list_priority`, `compile_threads`, `join_wake` | Já configuráveis no launcher |

Observação sobre o guia: ele cita PresentMon/CapFrameX. Eles funcionam, mas o benchmark e o F9
internos já separam FPS real de FPS gerado, que é a regra de ouro do guia.

## 3. Oportunidades classificadas

Impacto e risco: Alto / Médio / Baixo. Evidência: o que já se sabe hoje.

| # | Oportunidade | Impacto | Complexidade | Risco | Evidência |
|---|---|---|---|---|---|
| 1 | **Medição de referência no PC** (sem acesso remoto, sem FG, rota fixa do benchmark, 3 execuções, cache frio e quente) | Pré-requisito | Baixa | Nenhum | O número 20–24 veio por acesso remoto, que já custa FPS |
| 2 | **Perfis gráficos no launcher** (Desempenho / Equilibrado / Qualidade) preenchendo as opções que já existem | Médio–Alto se for GPU | Baixa–Média (JSON + PowerShell + i18n) | Baixo | Todas as opções da tabela do guia existem, menos "densidade populacional" direta |
| 3 | **Diagnóstico de gargalo** com `LARP_CARD_TIMES`, `profile_sampler.ps1` e F9 (GPU %) | Decide tudo o resto | Baixa | Nenhum | Ferramentas já no repo |
| 4 | Testar `LARP_EVEN_PACING=1` no benchmark | Médio (fluidez, 1% low) | Baixa (só medir) | Baixo | Documentado como "não medido" |
| 5 | Testar `LARP_SUBMIT_AHEAD=1` se o gargalo for CPU na thread de submissão | Médio | Baixa (só medir) | Médio (opt-in, menos testado) | Portado do upstream, desligado por padrão |
| 6 | Shader cache: confirmar que a 2ª execução não recompila e que `pipeline_hold=all` elimina travadas | Médio (engasgos) | Baixa | Baixo | Cache já é content-addressed; `hitch.rs` mostra esperas por pipeline |
| 7 | VRAM: `LARP_STREAM_AUTO=1` para placas de 12 GB e checar orçamento no F9 | Baixo–Médio | Baixa | Baixo–Médio | Opção existe, opt-in |
| 8 | FSR: padrão do código é `performance`, recomendado é `balanced`; validar qual rende mais na 6700 XT | Médio se for GPU | Baixa | Baixo | `launcher-options.json` |
| 9 | Otimizações de código na camada (cópias de memória, barreiras, submissão) | Potencialmente alto | Alta | Alto | Só depois de 1 e 3; precisa de toolchain Rust que o PC não tem |
| 10 | Geração de quadros como último passo, nunca como "FPS real" | Alto no FPS exibido | Baixa | Médio (artefatos) | XeSS FG já é o padrão; contar só o FPS real nas metas |

## 4. Proposta de mapeamento dos perfis

Valores em inglês, como estão no `options.ini`. A confirmar no benchmark antes de fixar.

| Opção | Desempenho | Equilibrado | Qualidade |
|---|---|---|---|
| `resolution` | 1920x1080 | 1920x1080 | 2560x1440 |
| `upscaler` / `upscaler_mode` | fsr / performance | fsr / balanced | fsr / quality |
| `texture_quality` | high | high | high |
| `directional_shadow_quality`, `local_shadow_quality` | low | medium | high |
| `reflection_quality` | low | medium | high |
| `volumetrics_quality` | low | medium | high |
| `rt_directional_shadows` / `rt_dynamic_shadows` | low / off | low / off | default |
| `object_detail_distance`, `grass_lod` | 0.5 | 0.75 | 1 |
| `motion_blur` | off | off | default |
| `frame_generation` | off | off | off |

"Densidade populacional" não tem uma opção direta exposta; `vehicle_hd_count` e as distâncias
de detalhe são o mais próximo.

## 5. Limitações desta auditoria

- O PC não tem toolchain Rust: nada foi compilado; testes de binário usam a release em `F:\larp-run`.
- Leitura parcial: os arquivos maiores (`host.rs`, `draw.rs`, `lower.rs`) foram mapeados pelo papel, não lidos linha a linha.
- Nenhum ganho está garantido; tudo acima são hipóteses até a medição do item 1.
