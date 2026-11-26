---
item_ids:
- tconstruct:scorched_faucet
- tconstruct:seared_faucet
---

# Grifos

<GameScene zoom="3" interactive={true}>
  <ImportStructure src="/scenes/setup_puny_smelting_moving_fluids_faucets.snbt" />
  <IsometricCamera yaw="45" pitch="30" />
</GameScene>

Para todas tus necesidades de cocina y baño... ejem, digo, de transporte de fluidos.

Los grifos son la vía principal para extraer fluidos de fundidores, tanques o recipientes válidos. Colócalo en el bloque y haz clic derecho para verter el contenido en el contenedor de abajo.

Los grifos verterán desde los lados o la base del bloque conectado hacia el espacio que se encuentre directamente debajo del propio grifo.

Responden a redstone: una palanca activa hará que vierta constantemente. Un pulso de redstone verterá contenido hasta que el destino se llene o la fuente se agote por completo.
