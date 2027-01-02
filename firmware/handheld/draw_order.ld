/* The code that draws the screens, side by side in the flash.
 *
 * It runs from the flash through the instruction cache of the ESP32-S3: 32 KB, 8 ways. A line of
 * the Consoles screen runs most of that. Where the linker had put it all over the firmware,
 * parts of it pushed each other out, more or less with every build: Consoles took 54 ms for a frame
 * in one and 63 ms in the next, with the same theme. This order takes no RAM.
 *
 * The names are those of Rust (v0 mangling), without the hash of the crate. Each ends with `*`: the
 * compiler adds to some of them, and not in every build. A name that matches
 * nothing changes nothing but the speed: scripts/rev2/check_draw_order.py looks at
 * the firmware that came out. */
.flash.text :
{
  /* What every line of every screen runs. */
  *(.literal._R*8handheld2ui*5frame10paint_line* .text._R*8handheld2ui*5frame10paint_line*)
  *(.literal._R*8handheld2ui5frame5State*10paint_line* .text._R*8handheld2ui5frame5State*10paint_line*)
  *(.literal._R*8handheld2ui9wallpaper5paint* .text._R*8handheld2ui9wallpaper5paint*)
  *(.literal._R*8handheld2ui4look4draw* .text._R*8handheld2ui4look4draw*)
  *(.literal._R*8handheld2ui4look5shade* .text._R*8handheld2ui4look5shade*)
  *(.literal._R*8handheld2ui4look5write* .text._R*8handheld2ui4look5write*)
  *(.literal._R*8handheld2ui4look*Look7caption* .text._R*8handheld2ui4look*Look7caption*)
  *(.literal._R*8handheld2ui4draw*4Span* .text._R*8handheld2ui4draw*4Span*)
  *(.literal._R*8handheld2ui4draw7rounded* .text._R*8handheld2ui4draw7rounded*)
  *(.literal._R*8handheld2ui4draw*4Font5glyph* .text._R*8handheld2ui4draw*4Font5glyph*)
  *(.literal._R*8handheld2ui4draw*4Font3fit* .text._R*8handheld2ui4draw*4Font3fit*)
  *(.literal._R*8handheld2ui4draw*4Font10text_width* .text._R*8handheld2ui4draw*4Font10text_width*)
  *(.literal._R*8handheld2ui5pixel*5blend* .text._R*8handheld2ui5pixel*5blend*)
  *(.literal._R*8handheld2ui6chrome*Chrome5paint* .text._R*8handheld2ui6chrome*Chrome5paint*)
  *(.literal._R*8handheld2ui6chrome*Chrome11status_text* .text._R*8handheld2ui6chrome*Chrome11status_text*)
  *(.literal._R*8handheld2ui4logo*Argb1555* .text._R*8handheld2ui4logo*Argb1555*)
  *(.literal._R*8handheld2ui4logo3mix* .text._R*8handheld2ui4logo3mix*)
  *(.literal._R*8handheld2ui4logo*9Lettering2at* .text._R*8handheld2ui4logo*9Lettering2at*)
  *(.literal._R*8handheld2ui10power_menu*9PowerMenu5paint* .text._R*8handheld2ui10power_menu*9PowerMenu5paint*)
  *(.literal._R*8handheld2ui*7compose* .text._R*8handheld2ui*7compose*)
  *(.literal._R*8handheld2ui7widgets*Argb1555* .text._R*8handheld2ui7widgets*Argb1555*)
  *(.literal._R*8handheld2ui5pixel*9blend_pre* .text._R*8handheld2ui5pixel*9blend_pre*)
  *(.literal._R*8handheld2ui4draw*6as_str* .text._R*8handheld2ui4draw*6as_str*)
  *(.literal._R*8handheld2ui6chrome*Chrome9note_rect* .text._R*8handheld2ui6chrome*Chrome9note_rect*)
  *(.literal._R*8handheld2ui10power_menu*9PowerMenu4rect* .text._R*8handheld2ui10power_menu*9PowerMenu4rect*)
  *(.literal._R*4core3str8converts9from_utf8* .text._R*4core3str8converts9from_utf8*)
  *(.literal._R*5mutex*5Mutex4lock* .text._R*5mutex*5Mutex4lock*)
  *(.literal._R*5mutex*5Mutex6unlock* .text._R*5mutex*5Mutex6unlock*)
  *(.literal.pthread_mutex_lock .text.pthread_mutex_lock)
  *(.literal.pthread_mutex_lock_internal .text.pthread_mutex_lock_internal)
  *(.literal.pthread_mutex_unlock .text.pthread_mutex_unlock)
  /* The Games screen. */
  *(.literal._R*8handheld2ui12games_screen*Argb1555* .text._R*8handheld2ui12games_screen*Argb1555*)
  *(.literal._R*8handheld2ui10games_tags*Argb1555* .text._R*8handheld2ui10games_tags*Argb1555*)
  /* The Consoles and the Cores screen. */
  *(.literal._R*8handheld2ui12cores_screen*Argb1555* .text._R*8handheld2ui12cores_screen*Argb1555*)
  *(.literal._R*8handheld2ui12cores_screen*13columns_exact* .text._R*8handheld2ui12cores_screen*13columns_exact*)
  *(.literal._R*8handheld2ui12cores_screen*5Files4name* .text._R*8handheld2ui12cores_screen*5Files4name*)
  *(.literal._R*8handheld2ui11console_art* .text._R*8handheld2ui11console_art*)
  /* What opens over the Games screen. */
  *(.literal._R*8handheld2ui12games_panels*Argb1555* .text._R*8handheld2ui12games_panels*Argb1555*)
  *(.literal._R*8handheld2ui10games_keys*Argb1555* .text._R*8handheld2ui10games_keys*Argb1555*)
  /* The other screens. */
  *(.literal._R*8handheld2ui*Argb1555* .text._R*8handheld2ui*Argb1555*)
}
