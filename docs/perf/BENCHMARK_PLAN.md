# Plano de benchmark

## Ferramenta

Benchmark integrado do launcher (`launcher2.ps1`, página Benchmark):
- rota gravada e repetível (`route-<n>.txt` em `bin\benchmark\` ou `data\benchmark\`), reproduzida pelo próprio jogo;
- 3 repetições por padrão;
- grava em `data\benchmark\results.csv`: duração, quadros, FPS médio, 1% low, 0,1% low, rota;
- curva por segundo em `data\benchmark\curves\` e configurações da run em `data\benchmark\settings\`.

Complementos: overlay F9 (CPU, GPU, VRAM ao vivo), `logs\play.log` (`pipelines:`, `memory:`, quadros longos), `profile_sampler.ps1` para uso de CPU por thread e GPU.

## Protocolo

1. Registrar versão da release, commit, driver AMD, resolução e configurações (o launcher salva as configurações por run).
2. Rodar localmente, sem acesso remoto, sem geração de quadros, teto de FPS acima do esperado (ou `default`).
3. Shaders já aquecidos: fazer uma run descartada antes, ou usar "Load all shaders before the start".
4. 3 repetições da mesma rota. Anotar média das 3 para FPS médio e 1% low.
5. Mudar uma variável por vez. Repetir.
6. Fechar o jogo ao final.

## Ordem das medições

| Run | Mudança contra o baseline |
|---|---|
| A | Baseline: perfil atual do launcher |
| B | Resolução 1920x1080 |
| C | Upscaler FSR, modo performance |
| D | Sombras do sol + lâmpadas em low |
| E | Volumetria + GI em low |
| F | RT de sombras off |
| G | `LARP_KEPT_MIPS_MB=512` |
| H | `LARP_EVEN_PACING=1` com teto 30 |
