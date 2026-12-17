// The tests read the interface in French, its source language.
import { setLang } from './i18n';

setLang('fr');

// The existing tests exercise every field: the advanced studio.
import { setMode } from './mode';

setMode('advanced');
