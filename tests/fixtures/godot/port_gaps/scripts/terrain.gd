extends Node3D
## Paints a height mask from noise and shows it as a texture.

const SIZE := 16

var _noise: FastNoiseLite
var _mask: Image
var _texture: ImageTexture


func _ready() -> void:
	_noise = FastNoiseLite.new()
	_noise.seed = 21
	_noise.frequency = 0.1
	_mask = Image.create(SIZE, SIZE, false, Image.FORMAT_L8)
	for y in SIZE:
		for x in SIZE:
			var h := _noise.get_noise_2d(x, y) * 0.5 + 0.5
			_mask.set_pixel(x, y, Color(h, h, h))
	_texture = ImageTexture.create_from_image(_mask)
