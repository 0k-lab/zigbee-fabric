#include "nvm3_default.h"

void smhub_use_volatile_nvm(void);
sl_status_t __real_nvm3_initDefault(void);

sl_status_t __wrap_nvm3_initDefault(void)
{
  smhub_use_volatile_nvm();
  return __real_nvm3_initDefault();
}
