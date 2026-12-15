# LARP CrossAMD — Guia de otimização gráfica e desempenho

## 1. Hardware e objetivos

| Componente | Referência |
|---|---|
| CPU | Ryzen 7 5800X |
| GPU | Radeon RX 6700 XT |
| VRAM | 12 GB |
| RAM | 32 GB DDR4 |
| Sistema | Windows 11 |
| LARP | 1.4 (variante não confirmada) |
| FPS inicial relatado | 20–24 FPS via acesso remoto |
| Meta inicial | 30 FPS reais e estáveis |
| Meta secundária | 40 FPS |
| Overclock | Não utilizar |

**Limitação:** a disponibilidade do código-fonte integral, a licença, a arquitetura e os recursos gráficos da LARP precisam ser verificados. As otimizações abaixo são hipóteses de investigação, não funcionalidades confirmadas nem ganhos garantidos.

## 2. Perfis gráficos propostos

| Configuração | Performance | Equilibrado | Qualidade |
|---|---|---|---|
| Resolução de saída | 1080p | 1080p | 1440p |
| FSR | Performance | Balanced | Quality |
| Texturas | Alta | Alta | Alta |
| Sombras | Baixa | Média | Alta |
| Reflexos | Baixo | Médio | Alto |
| Volumetria | Baixa | Média | Alta |
| Ray tracing | Desativado | Desativado | Conforme suporte |
| Densidade populacional | Baixa | Média | Alta |
| Distância de renderização | Baixa | Média | Alta |
| Motion blur | Desativado | Desativado | Opcional |
| Geração de quadros | Opcional | Opcional | Opcional |

Aplicar somente opções efetivamente suportadas. Não desativar recursos essenciais à renderização. Testar primeiro sem geração de quadros.

## 3. Oportunidades de otimização

| Área | Investigação | Benefício esperado |
|---|---|---|
| Shader cache | Reutilizar shaders compilados com invalidação correta | Menos engasgos |
| VRAM | Investigar alocações, transferências e pressão de memória | Estabilidade |
| Processamento assíncrono | Identificar operações paralelizáveis e esperas | FPS |
| Sincronização CPU/GPU | Investigar barreiras e filas ociosas | FPS e latência |
| Multithreading | Identificar tarefas serializadas desnecessariamente | Utilização da CPU |
| Upscaling | Avaliar FSR e resolução dinâmica, se suportados | FPS e qualidade |
| Frame pacing | Reduzir irregularidade dos tempos de quadro | Fluidez |

## 4. Diagnóstico de gargalos

| Sintoma | Possível causa |
|---|---|
| GPU entre 95% e 100% | Limitação gráfica |
| GPU baixa e um núcleo da CPU saturado | Gargalo de CPU |
| CPU e GPU pouco utilizadas | Esperas ou sincronização |
| VRAM próxima do limite | Pressão de memória |
| Travamentos em novas áreas | Shaders ou streaming de recursos |
| FPS razoável com engasgos | Frame pacing irregular |
| Reduzir resolução não melhora FPS | Possível gargalo fora da GPU |

São indícios, não diagnósticos definitivos. Confirmar com profiling.

## 5. Metas de desempenho

| FPS | Frametime | Ganho sobre 24 FPS |
|---:|---:|---:|
| 24 | 41,67 ms | Referência |
| 30 | 33,33 ms | +25% |
| 35 | 28,57 ms | +45,8% |
| 40 | 25,00 ms | +66,7% |
| 60 | 16,67 ms | +150% |

Para passar de 24 para 30 FPS, é necessário reduzir o tempo médio por quadro em 8,33 ms (20%). As metas não são previsões de desempenho.

## 6. Ferramentas

| Ferramenta | Finalidade | Link |
|---|---|---|
| Codex | Análise e desenvolvimento | [Acessar](https://chatgpt.com/codex) |
| CapFrameX | Benchmark | [Site](https://www.capframex.com/) |
| PresentMon | FPS e frametime | [GitHub](https://github.com/GameTechDev/PresentMon) |
| AMD Radeon GPU Profiler | Profiling gráfico | [Site](https://gpuopen.com/rgp/) |
| AMD Radeon Memory Visualizer | Análise de VRAM | [Site](https://gpuopen.com/rmv/) |
| Microsoft PIX | Diagnóstico DirectX 12 | [Site](https://devblogs.microsoft.com/pix/) |
| HWiNFO | Sensores e temperaturas | [Site](https://www.hwinfo.com/) |
| RenderDoc | Diagnóstico de renderização | [Site](https://renderdoc.org/) |

Validar a compatibilidade de cada ferramenta com a aplicação.

## 7. Roadmap de desenvolvimento

### Fase 0 — Preparação
- [ ] Obter código-fonte legítimo.
- [ ] Validar licença e dependências.
- [ ] Criar fork experimental, se permitido.
- [ ] Preservar a instalação funcional.

### Fase 1 — Diagnóstico
- [ ] Registrar benchmark original presencialmente.
- [ ] Medir FPS médio, 1% low e frametime.
- [ ] Registrar CPU, GPU, VRAM e temperaturas.
- [ ] Identificar gargalos com profiling.

### Fase 2 — Performance
- [ ] Investigar shader cache.
- [ ] Investigar gerenciamento de memória.
- [ ] Analisar sincronização CPU/GPU.
- [ ] Testar otimizações individualmente.

### Fase 3 — Gráficos
- [ ] Mapear configurações disponíveis.
- [ ] Investigar suporte a FSR.
- [ ] Criar perfis gráficos.
- [ ] Comparar qualidade visual.

### Fase 4 — Validação
- [ ] Comparar benchmarks antes e depois.
- [ ] Testar estabilidade por 60 minutos.
- [ ] Verificar regressões gráficas.
- [ ] Documentar e publicar versão experimental, se permitido.

## 8. Protocolo de benchmark

1. Registrar versão, commit, driver, resolução e configurações.
2. Executar localmente, sem acesso remoto e sem geração de quadros.
3. Usar o mesmo cenário e percurso, com duração fixa e pelo menos três repetições.
4. Separar testes com cache frio e cache aquecido.
5. Registrar FPS médio, 1% low, frametime, utilização de CPU/GPU, VRAM, temperatura e falhas.
6. Alterar apenas uma variável por vez e repetir o teste.
7. Comparar resultados e qualidade visual. Reverter regressões.

| Build | Resolução | FPS médio | 1% low | Frametime | VRAM | Temperatura GPU | Falhas |
|---|---|---|---|---|---|---|---|
| Original | A medir | A medir | A medir | A medir | A medir | A medir | A medir |
| Experimental | | | | | | | |

## 9. Prompt inicial para o Codex

```text
Atue como engenheiro sênior de computação gráfica, sistemas de baixo nível e otimização de desempenho.

Projeto: LARP CrossAMD (nome provisório).
Objetivo: investigar e otimizar o código-fonte legitimamente disponível, priorizando desempenho, estabilidade e qualidade gráfica em AMD RDNA 2.

Hardware: Ryzen 7 5800X, RX 6700 XT 12 GB, 32 GB DDR4, Windows 11.
Referência relatada: 20–24 FPS na LARP 1.4, via acesso remoto.
Meta inicial: 30 FPS reais e estáveis.

Regras obrigatórias:
- Validar licença e disponibilidade do código-fonte.
- Não modificar arquivos proprietários do GTA VI nem contornar DRM ou mecanismos de proteção.
- Não utilizar overclock.
- Preservar a versão funcional original.
- Pesquisar soluções existentes antes de desenvolver novas.
- Não inventar funções, parâmetros ou recursos inexistentes.
- Não sacrificar estabilidade em troca de FPS.

Primeira tarefa: realizar auditoria do repositório sem modificar o código.
Identificar arquitetura, linguagens, dependências, processo de compilação, pipeline gráfico (quando disponível), gerenciamento de memória, shader cache, sincronização CPU/GPU, possíveis gargalos, configurações gráficas e ferramentas de profiling compatíveis.

Criar ARCHITECTURE.md, PERFORMANCE_AUDIT.md, BENCHMARK_PLAN.md e ROADMAP.md.
Classificar oportunidades por impacto esperado, complexidade, risco e evidência disponível.
Não implementar otimizações antes da validação do diagnóstico.
```

## 10. Regra de ouro

Medir antes de modificar. Preservar a versão funcional, validar cada alteração isoladamente e separar FPS real de FPS gerado. Caso o repositório contenha somente configurações e ferramentas auxiliares, limitar o trabalho ao que estiver efetivamente disponível e autorizado.
