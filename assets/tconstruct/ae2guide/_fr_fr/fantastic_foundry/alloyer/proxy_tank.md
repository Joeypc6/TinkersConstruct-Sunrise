---
item_ids:
- tconstruct:scorched_proxy_tank
---

# Réservoir Proxy

<GameScene zoom="3" interactive={true}>
  <ImportStructure src="/scenes/setup_fantastic_foundry_alloyer_proxy_tank.snbt" />
  <IsometricCamera yaw="45" pitch="30" />
</GameScene>

<ItemImage id="tconstruct:scorched_proxy_tank" scale="2" />

Le réservoir proxy est idéal pour remplir ou vider des objets à fluide de taille variable, comme les outils avec réservoirs. Il suffit de placer l’outil dans le réservoir, puis de le remplir avec des objets à fluide, des robinets ou des canaux.

Ce design ne fonctionne malheureusement pas bien avec les conteneurs comme les seaux ou les bidons en cuivre, car leur taille rigide empêche les robinets de les remplir lentement. Il vaut mieux utiliser un bloc de moulage pour ceux-là.
