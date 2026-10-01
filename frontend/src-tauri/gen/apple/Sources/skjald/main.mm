#import <Foundation/Foundation.h>
#include "bindings/bindings.h"

// LOCAL MODIFICATION (not produced by `tauri ios init`): BGTaskScheduler.register must run
// before the app finishes launching, and Tauri's UIApplication/AppDelegate are created inside
// ffi::start_app(), so it is registered here first. The class lives in tauri-plugin-eventkit
// (BackgroundReminderRefresh.swift) and is looked up by name, as SkjaldLiveActivityController
// is, so this file needs no Swift bridging header. If the class is missing the app still
// launches; it just has no background refresh.
static void SkjaldRegisterBackgroundRefresh(void) {
	Class cls = NSClassFromString(@"SkjaldBackgroundRefresh");
	SEL sel = NSSelectorFromString(@"register");
	if (cls && [cls respondsToSelector:sel]) {
		IMP imp = [cls methodForSelector:sel];
		((void (*)(id, SEL))imp)(cls, sel);
	}
}

int main(int argc, char * argv[]) {
	SkjaldRegisterBackgroundRefresh();
	ffi::start_app();
	return 0;
}
