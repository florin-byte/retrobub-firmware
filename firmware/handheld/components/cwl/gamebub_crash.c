#include "gamebub_cwl.h"
#include "esp_private/panic_internal.h"
#include "esp_private/freertos_debug.h"
#include "esp_attr.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "xtensa_context.h"
#include <string.h>

extern bool g_panic_abort;
extern char *g_panic_abort_details;

const char *gamebub_crash_reason(const void *raw)
{
    const panic_info_t *info = raw;
    // The default stack-overflow hook includes the offending task name here.
    if (g_panic_abort && g_panic_abort_details) {
        return g_panic_abort_details;
    }
    return info && info->reason ? info->reason : "Unknown ESP-IDF panic";
}

// GB-381: the registers, the stack above the faulting frame and every task's stack, kept over the
// restart. The return addresses alone did not explain a crash whose cause was a register restored
// from the wrong place (GB-382).
static RTC_NOINIT_ATTR gamebub_crash_dump_t s_dump;

static bool in_ram(uint32_t at)
{
    return at >= 0x3FC88000u && at < 0x3FD00000u;
}

void gamebub_crash_capture(const void *raw)
{
    const panic_info_t *info = raw;
    memset(&s_dump, 0, sizeof(s_dump));
    const XtExcFrame *frame = info ? info->frame : NULL;
    if (frame) {
        s_dump.regs[0] = frame->pc;
        s_dump.regs[1] = frame->ps;
        const long *a = &frame->a0;
        for (int i = 0; i < 16; i++) {
            s_dump.regs[2 + i] = a[i];
        }
        s_dump.regs[18] = frame->exccause;
        s_dump.regs[19] = frame->excvaddr;
        uint32_t sp = (uint32_t)frame->a1 & ~3u;
        // From the base save area under the frame up to 1.5 KB above it.
        s_dump.stack_at = sp - 16;
        for (int i = 0; i < GAMEBUB_CRASH_STACK_WORDS; i++) {
            uint32_t at = s_dump.stack_at + 4u * i;
            if (!in_ram(at)) {
                break;
            }
            s_dump.stack[i] = *(const uint32_t *)at;
            s_dump.stack_words = i + 1;
        }
    }
    TaskIterator_t it = {0};
    // The answer is the index of the task's list; -1 once every task was seen.
    while (s_dump.tasks < GAMEBUB_CRASH_TASKS && xTaskGetNext(&it) != -1) {
        TaskHandle_t task = it.pxTaskHandle;
        if (!task) {
            continue;
        }
        gamebub_crash_task_t *out = &s_dump.task[s_dump.tasks++];
        strncpy(out->name, pcTaskGetName(task), sizeof(out->name) - 1);
        out->stack_start = (uint32_t)pxTaskGetStackStart(task);
        out->stack_free = uxTaskGetStackHighWaterMark(task);
    }
    s_dump.magic = GAMEBUB_CRASH_DUMP_MAGIC;
}

gamebub_crash_dump_t *gamebub_crash_dump(void)
{
    return &s_dump;
}
