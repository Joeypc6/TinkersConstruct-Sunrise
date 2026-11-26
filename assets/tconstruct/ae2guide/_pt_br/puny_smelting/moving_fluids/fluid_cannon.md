---
item_ids:
- tconstruct:seared_fluid_cannon
---

# Tanque Proxy

<GameScene zoom="3" interactive={true}>
  <ImportStructure src="/scenes/setup_puny_smelting_moving_fluids_fluid_cannon.snbt" />
  <IsometricCamera yaw="45" pitch="30" />
</GameScene>

<ItemImage id="tconstruct:scorched_proxy_tank" scale="2" />

O tanque proxy é ótimo para encher ou esvaziar itens de fluido de tamanho variável, como ferramentas com tanques. Basta colocar a ferramenta no tanque e enchê-la usando itens de fluido, torneiras ou canais.

Infelizmente, esse design não funciona bem com recipientes como baldes ou latas de cobre, pois seu tamanho fixo impede que as torneiras os encham lentamente. Para esses, é melhor usar um bloco de fundição.
