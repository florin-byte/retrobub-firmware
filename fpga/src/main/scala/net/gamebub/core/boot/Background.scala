package net.gamebub.core.boot

import chisel3._
import chisel3.util._
import lib.mem.{MemoryInterface, RegisterMap}
import lib.video.ColorRGB
import net.gamebub.framework.interface.VideoV0

/// One color, set by the firmware. The firmware draws everything that is seen over it.
class Background(video: VideoV0) extends Module {
  val io = IO(new Bundle {
    val registers = new MemoryInterface(addressWidth = 16, dataWidth = 32)

    val video_ = video.cloneType
  })

  val regX = RegInit(0.U(log2Ceil(video.videoWidth + 1).W))
  val regY = RegInit(0.U(log2Ceil(video.videoHeight + 1).W))
  // 0xRRGGBB
  val regBgColor = RegInit(0xE8E8E8.U(24.W))
  val (_, frame) = Counter(true.B, 16 * 1024 * 1024 / 60)

  io.registers <> RegisterMap(
    addressWidth = 8,
    dataWidth = 32,
    entries = Seq(
      // 0x0, 0x4 and 0xC to 0x14 were the logo that was here up to v0.9.0: writes do nothing.
      0x8 -> RegisterMap.Entry.rw(regBgColor),
    )
  )

  io.video_.dataEnable := false.B
  io.video_.hblank := false.B
  io.video_.vblank := false.B

  when (regY === video.videoHeight.U) {
    io.video_.vblank := true.B
  } .elsewhen (regX === video.videoWidth.U) {
    io.video_.hblank := true.B
    regX := 0.U
    regY := regY + 1.U
  } .otherwise {
    io.video_.dataEnable := true.B
    regX := regX + 1.U
  }

  when (frame) {
    regX := 0.U
    regY := 0.U
  }

  val color = Wire(ColorRGB(5))
  color.r := regBgColor(23, 19)
  color.g := regBgColor(15, 11)
  color.b := regBgColor(7, 3)
  io.video_.data := color
}
