---
item_ids:
- tconstruct:scorched_faucet
- tconstruct:seared_faucet
---

# 蛇口

<GameScene zoom="3" interactive={true}>
  <ImportStructure src="/scenes/setup_puny_smelting_moving_fluids_faucets.snbt" />
  <IsometricCamera yaw="45" pitch="30" />
</GameScene>

全てのキッチンとバスルーム…液体を移動させたい場所に。

蛇口は、溶融器、乾式精錬炉、タンク、または有効な液体コンテナから液体を取り出す主要な方法です。単純にそれをブロックに設置し、右クリックすると液体を下のコンテナに注ぎ出します。

蛇口は、接続されたブロックの側面または底面から、蛇口の直下のブロックに注ぎ出します。

蛇口はレッドストーン信号に反応するので、その隣にレバーを置いてオンにするだけで中身を注ぎ出せます。レッドストーンパルスを送ることで、搬入先がいっぱいになるか排出元が空になるまで中身を注ぎ続けます。
