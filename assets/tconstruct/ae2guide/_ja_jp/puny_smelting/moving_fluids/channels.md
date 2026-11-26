---
item_ids:
- tconstruct:seared_channel
- tconstruct:scorched_channel
---

# チャネル

<GameScene zoom="3" interactive={true}>
  <ImportStructure src="/scenes/setup_puny_smelting_moving_fluids_channels.snbt" />
  <IsometricCamera yaw="45" pitch="30" />
</GameScene>

あなたは内なる自己を他の場所に移動させるためにチャネリングしなければなりません。

チャネルで、上部または入力として設定された側面から液体を流し込むことができます。また、下部または出力として設定された側面から排出させることができます。

チャネルの内側には、液体が移動する方向を示す矢印があります。チャネルの側面を右クリックすると、入力用、出力用、入出力なしの切り替えができます。チャネルの中央を右クリックすると、その下に有効な液体コンテナがある場合、真下へ排出するよう設定できます。チャネルは上向きには流せません。

チャネルはレッドストーン信号に反応します。信号を切り替えると、下向きの出力のオンオフが切り替わります。
